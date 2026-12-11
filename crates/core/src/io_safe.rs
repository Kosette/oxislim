use crate::config::{OptimizeConfig, OutputMode};
use std::collections::HashSet;
use std::fs::{self, FileTimes};
use std::io::Write;
use std::path::{Path, PathBuf};
use thiserror::Error;
use walkdir::WalkDir;

/// Standard 8-byte PNG signature.
pub const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

#[derive(Debug, Error)]
pub enum IoSafeError {
    #[error("无法读取文件: {0}")]
    ReadFailed(#[source] std::io::Error),
    #[error("无法写入临时文件或目标文件: {0}")]
    WriteFailed(#[source] std::io::Error),
    #[error("输出目录未配置")]
    MissingOutputDir,
    #[error("将原文件移至回收站失败: {0}")]
    TrashFailed(String),
}

/// Discovered PNG input file with an optional root directory for preserving relative output paths.
#[derive(Debug, Clone)]
pub struct DiscoveredFile {
    pub path: PathBuf,
    pub root_dir: Option<PathBuf>,
    pub size: u64,
}

/// Checks whether a file path has a `.png` or `.apng` extension (case-insensitive).
pub fn is_png_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "png" | "apng"))
        .unwrap_or(false)
}

/// Checks if raw bytes begin with the valid 8-byte PNG magic header.
pub fn has_png_magic(bytes: &[u8]) -> bool {
    bytes.len() >= PNG_SIGNATURE.len() && bytes[..8] == PNG_SIGNATURE
}

/// Recursively collects PNG/APNG files from a list of dropped or selected file/directory paths.
pub fn collect_png_files(inputs: &[PathBuf]) -> Vec<DiscoveredFile> {
    let mut seen = HashSet::new();
    let mut results = Vec::new();

    for input in inputs {
        if input.is_dir() {
            let root = input.clone();
            for entry in WalkDir::new(input)
                .follow_links(false)
                .into_iter()
                .filter_map(Result::ok)
            {
                let path = entry.path();
                if path.is_file() && is_png_extension(path) {
                    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
                    if seen.insert(canonical) {
                        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                        results.push(DiscoveredFile {
                            path: path.to_path_buf(),
                            root_dir: Some(root.clone()),
                            size,
                        });
                    }
                }
            }
        } else if input.is_file() && is_png_extension(input) {
            let canonical = fs::canonicalize(input).unwrap_or_else(|_| input.clone());
            if seen.insert(canonical) {
                let size = fs::metadata(input).map(|m| m.len()).unwrap_or(0);
                results.push(DiscoveredFile {
                    path: input.clone(),
                    root_dir: None,
                    size,
                });
            }
        }
    }

    results
}

/// Computes the destination path for a given source file under the active `OptimizeConfig`.
pub fn resolve_output_path(
    src: &Path,
    root_dir: Option<&Path>,
    cfg: &OptimizeConfig,
) -> Result<PathBuf, IoSafeError> {
    match cfg.output_mode {
        OutputMode::Overwrite => Ok(src.to_path_buf()),
        OutputMode::Suffix => {
            let suffix = if cfg.suffix.trim().is_empty() {
                "_opt"
            } else {
                cfg.suffix.trim()
            };
            let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("image");
            let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("png");
            let filename = format!("{stem}{suffix}.{ext}");
            Ok(src.with_file_name(filename))
        }
        OutputMode::Directory => {
            let out_root = cfg
                .output_dir
                .as_ref()
                .ok_or(IoSafeError::MissingOutputDir)?;
            if cfg.preserve_directory_structure
                && let Some(root) = root_dir
                && let Ok(rel) = src.strip_prefix(root)
            {
                let folder_name = root.file_name().map(PathBuf::from).unwrap_or_default();
                return Ok(out_root.join(folder_name).join(rel));
            }
            let filename = src
                .file_name()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("output.png"));
            Ok(out_root.join(filename))
        }
    }
}

/// Safely writes optimized bytes to `dst` using a same-directory temp file and atomic replacement.
/// Preserves the original modification time if `preserve_mtime` is enabled.
pub fn write_optimized_safely(
    src: &Path,
    dst: &Path,
    bytes: &[u8],
    cfg: &OptimizeConfig,
) -> Result<(), IoSafeError> {
    let original_mtime = if cfg.preserve_mtime {
        fs::metadata(src).ok().and_then(|m| m.modified().ok())
    } else {
        None
    };

    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(IoSafeError::WriteFailed)?;
    }

    let parent = dst.parent().unwrap_or_else(|| Path::new("."));
    let tmp_name = format!(
        ".oxislim_tmp_{}_{}.png",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let tmp_path = parent.join(tmp_name);

    // Write and flush to temporary file first to avoid ever corrupting target on crash/disk-full.
    let write_res = (|| -> Result<(), std::io::Error> {
        let mut f = fs::File::create(&tmp_path)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        if let Some(mtime) = original_mtime {
            let times = FileTimes::new().set_modified(mtime);
            let _ = f.set_times(times);
        }
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(IoSafeError::WriteFailed(err));
    }

    let is_overwrite = cfg.output_mode == OutputMode::Overwrite && src == dst;
    if is_overwrite
        && cfg.move_original_to_trash
        && dst.exists()
        && let Err(err) = trash::delete(dst)
    {
        let _ = fs::remove_file(&tmp_path);
        return Err(IoSafeError::TrashFailed(err.to_string()));
    }

    // On Windows, `fs::rename` fails if the destination exists; remove or replace cleanly.
    #[cfg(windows)]
    if dst.exists() {
        // Attempt rename directly first; if blocked by existing destination, swap via backup.
        if fs::rename(&tmp_path, dst).is_err() {
            let bak_path = parent.join(format!(
                ".oxislim_bak_{}_{}.png",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            if let Err(err) = fs::rename(dst, &bak_path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(IoSafeError::WriteFailed(err));
            }
            if let Err(err) = fs::rename(&tmp_path, dst) {
                // Roll back original file if swapping in new file fails.
                let _ = fs::rename(&bak_path, dst);
                let _ = fs::remove_file(&tmp_path);
                return Err(IoSafeError::WriteFailed(err));
            }
            let _ = fs::remove_file(&bak_path);
        }
    } else if let Err(err) = fs::rename(&tmp_path, dst) {
        let _ = fs::remove_file(&tmp_path);
        return Err(IoSafeError::WriteFailed(err));
    }

    #[cfg(not(windows))]
    if let Err(err) = fs::rename(&tmp_path, dst) {
        let _ = fs::remove_file(&tmp_path);
        return Err(IoSafeError::WriteFailed(err));
    }

    Ok(())
}

/// Human-readable byte size formatting (e.g. `1.42 MB`, `892 KB`).
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;

    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
