use crate::config::{OptimizeConfig, OutputMode, validate_suffix};
use std::collections::HashSet;
use std::fs::{self, FileTimes, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use thiserror::Error;
use walkdir::WalkDir;

/// Standard 8-byte PNG signature.
pub const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// Monotonic sequence number ensuring unique temporary/backup filenames across concurrent threads
/// even when the OS clock granularity (e.g. Windows ~0.5-15ms) yields identical timestamps.
static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Error)]
pub enum IoSafeError {
    #[error("无法读取文件: {0}")]
    ReadFailed(#[source] std::io::Error),
    #[error("无法写入临时文件或目标文件: {0}")]
    WriteFailed(#[source] std::io::Error),
    #[error("输出目录未配置")]
    MissingOutputDir,
    #[error("后缀名无效: {0}")]
    InvalidSuffix(String),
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
///
/// Optimized for NTFS: checks extension & `DirEntry::file_type()` in memory before touching disk,
/// canonicalizes only top-level roots, and reuses `WalkDir`'s cached metadata (`WIN32_FIND_DATAW`).
pub fn collect_png_files(inputs: &[PathBuf]) -> Vec<DiscoveredFile> {
    let mut seen = HashSet::new();
    let mut results = Vec::new();

    for input in inputs {
        let canon_input = fs::canonicalize(input).unwrap_or_else(|_| input.clone());
        let Ok(top_meta) = fs::metadata(&canon_input) else {
            continue;
        };

        if top_meta.is_dir() {
            let root = canon_input;
            for entry in WalkDir::new(&root)
                .follow_links(false)
                .into_iter()
                .filter_map(Result::ok)
            {
                if !entry.file_type().is_file() {
                    continue;
                }
                let path = entry.path();
                if !is_png_extension(path) {
                    continue;
                }
                if seen.insert(path_dedup_key(path)) {
                    let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    results.push(DiscoveredFile {
                        path: path.to_path_buf(),
                        root_dir: Some(root.clone()),
                        size,
                    });
                }
            }
        } else if top_meta.is_file()
            && is_png_extension(&canon_input)
            && seen.insert(path_dedup_key(&canon_input))
        {
            results.push(DiscoveredFile {
                path: canon_input,
                root_dir: None,
                size: top_meta.len(),
            });
        }
    }

    results
}

/// Reads a regular file in a single open+metadata+read pass, hinting sequential I/O on Windows NTFS
/// (`FILE_FLAG_SEQUENTIAL_SCAN`) to maximize cache read-ahead and avoid redundant metadata syscalls.
pub fn read_file_sequential(
    path: &Path,
    max_bytes: u64,
) -> Result<(Vec<u8>, fs::Metadata), ReadSequentialError> {
    use std::io::Read;

    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_SEQUENTIAL_SCAN (0x0800_0000) hints NTFS Cache Manager for single-pass reads.
        const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
        opts.custom_flags(FILE_FLAG_SEQUENTIAL_SCAN);
    }

    let file = opts.open(path).map_err(ReadSequentialError::Io)?;
    let meta = file.metadata().map_err(ReadSequentialError::Io)?;
    if !meta.is_file() {
        return Err(ReadSequentialError::NotRegularFile);
    }
    let declared_len = meta.len();
    if declared_len > max_bytes {
        return Err(ReadSequentialError::TooLarge {
            size: declared_len,
            limit: max_bytes,
        });
    }

    let mut buf = Vec::with_capacity(declared_len as usize);
    // Cap read to max_bytes + 1 so a file growing concurrently cannot bypass the memory limit.
    let mut limited = file.take(max_bytes.saturating_add(1));
    limited
        .read_to_end(&mut buf)
        .map_err(ReadSequentialError::Io)?;
    if (buf.len() as u64) > max_bytes {
        return Err(ReadSequentialError::TooLarge {
            size: buf.len() as u64,
            limit: max_bytes,
        });
    }

    Ok((buf, meta))
}

#[derive(Debug)]
pub enum ReadSequentialError {
    NotRegularFile,
    TooLarge { size: u64, limit: u64 },
    Io(std::io::Error),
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
            let suffix = validate_suffix(&cfg.suffix)
                .map_err(|reason| IoSafeError::InvalidSuffix(reason.to_string()))?;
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

/// Normalizes a path into a collision-detection key (case-insensitive on Windows/macOS).
fn path_dedup_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if cfg!(any(target_os = "windows", target_os = "macos")) {
        raw.to_ascii_lowercase()
    } else {
        raw.into_owned()
    }
}

/// Resolves collision-free destination paths for a batch of input files.
///
/// In `Directory` (or `Suffix`) mode, if multiple distinct inputs map to the same output path
/// (e.g., `a/icon.png` and `b/icon.png` written into a flat output directory), subsequent entries
/// automatically receive deterministic disambiguated names (`icon (2).png`, `icon (3).png`, ...).
pub fn resolve_batch_output_paths(
    inputs: &[(PathBuf, Option<PathBuf>)],
    cfg: &OptimizeConfig,
) -> Result<Vec<PathBuf>, IoSafeError> {
    let mut reserved = HashSet::with_capacity(inputs.len());
    let mut resolved = Vec::with_capacity(inputs.len());

    for (src, root_dir) in inputs {
        let base = resolve_output_path(src, root_dir.as_deref(), cfg)?;
        if cfg.output_mode == OutputMode::Overwrite {
            resolved.push(base);
            continue;
        }

        let key = path_dedup_key(&base);
        if reserved.insert(key) {
            resolved.push(base);
            continue;
        }

        // Disambiguate duplicate destination filename cleanly.
        let stem = base.file_stem().and_then(|s| s.to_str()).unwrap_or("image");
        let ext = base.extension().and_then(|e| e.to_str()).unwrap_or("png");

        let mut counter = 2usize;
        loop {
            let candidate = base.with_file_name(format!("{stem} ({counter}).{ext}"));
            if reserved.insert(path_dedup_key(&candidate)) {
                resolved.push(candidate);
                break;
            }
            counter += 1;
        }
    }

    Ok(resolved)
}

/// Allocates a unique sibling temp file with `O_CREAT | O_EXCL` (`create_new`) semantics.
///
/// Uses a non-`.png` extension (`.oxtmp`) so Windows Explorer thumbnailers and Search indexers
/// do not eagerly lock the temporary file before atomic rename.
fn create_unique_temp_file(
    parent: &Path,
    prefix: &str,
) -> Result<(PathBuf, fs::File), std::io::Error> {
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);

    for _ in 0..64 {
        let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!("~oxislim_{prefix}_{pid}_{seq}_{nanos}.oxtmp"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }

    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "无法创建唯一临时文件",
    ))
}

/// Generates a unique sibling backup path name for Windows fallback two-step swap.
#[cfg(windows)]
fn unique_backup_path(parent: &Path) -> PathBuf {
    let pid = std::process::id();
    let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    parent.join(format!("~oxislim_bak_{pid}_{seq}_{nanos}.oxtmp"))
}

/// Renames `from` to `to`, with short exponential backoff on Windows to survive transient
/// antivirus/indexer locks (e.g. Windows Defender holding a freshly written temp file briefly).
fn rename_with_retry(from: &Path, to: &Path) -> Result<(), std::io::Error> {
    #[cfg(windows)]
    {
        const DELAYS_MS: [u64; 4] = [20, 50, 100, 200];
        for (attempt, delay) in DELAYS_MS.iter().enumerate() {
            match fs::rename(from, to) {
                Ok(()) => return Ok(()),
                Err(err) => {
                    let transient = err.kind() == std::io::ErrorKind::PermissionDenied
                        || matches!(err.raw_os_error(), Some(5 | 32 | 33));
                    if !transient || attempt == DELAYS_MS.len() - 1 {
                        return Err(err);
                    }
                    std::thread::sleep(Duration::from_millis(*delay));
                }
            }
        }
        fs::rename(from, to)
    }

    #[cfg(not(windows))]
    {
        let _ = Duration::from_millis(0);
        fs::rename(from, to)
    }
}

/// Safely writes optimized bytes to `dst` using an exclusively created same-directory `.oxtmp` file
/// and atomic replacement. Preserves original file timestamps (modified, accessed, and creation
/// time on Windows) when `preserve_mtime` is enabled, reusing already-fetched source metadata when
/// supplied to avoid redundant NTFS `stat` syscalls.
pub fn write_optimized_safely(
    src: &Path,
    dst: &Path,
    bytes: &[u8],
    cached_src_meta: Option<&fs::Metadata>,
    cfg: &OptimizeConfig,
) -> Result<(), IoSafeError> {
    let fallback_meta = if cfg.preserve_mtime && cached_src_meta.is_none() {
        fs::metadata(src).ok()
    } else {
        None
    };
    let original_meta = if cfg.preserve_mtime {
        cached_src_meta.or(fallback_meta.as_ref())
    } else {
        None
    };

    let is_overwrite = cfg.output_mode == OutputMode::Overwrite && src == dst;
    let parent = dst.parent().unwrap_or_else(|| Path::new("."));
    if !is_overwrite && !parent.as_os_str().is_empty() {
        fs::create_dir_all(parent).map_err(IoSafeError::WriteFailed)?;
    }

    let (tmp_path, mut tmp_file) =
        create_unique_temp_file(parent, "tmp").map_err(IoSafeError::WriteFailed)?;

    // Pre-allocate NTFS extent and flush userspace buffers without forcing per-file volume
    // FlushFileBuffers (`sync_all`), keeping batch throughput high while atomic rename protects dst.
    let write_res = (|| -> Result<(), std::io::Error> {
        let _ = tmp_file.set_len(bytes.len() as u64);
        tmp_file.write_all(bytes)?;
        tmp_file.flush()?;
        if let Some(meta) = original_meta {
            apply_preserved_timestamps(&tmp_file, meta);
        }
        Ok(())
    })();
    drop(tmp_file);

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(IoSafeError::WriteFailed(err));
    }

    if is_overwrite
        && cfg.move_original_to_trash
        && let Err(err) = trash::delete(dst)
    {
        let _ = fs::remove_file(&tmp_path);
        return Err(IoSafeError::TrashFailed(err.to_string()));
    }

    // On Windows, `fs::rename` uses `MoveFileExW(..., MOVEFILE_REPLACE_EXISTING)` which replaces
    // `dst` in a single NTFS transaction. Fall back to backup-swap only if direct replace fails.
    #[cfg(windows)]
    if let Err(direct_err) = rename_with_retry(&tmp_path, dst) {
        if dst.exists() {
            let bak_path = unique_backup_path(parent);
            if let Err(err) = rename_with_retry(dst, &bak_path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(IoSafeError::WriteFailed(err));
            }
            if let Err(err) = rename_with_retry(&tmp_path, dst) {
                let _ = rename_with_retry(&bak_path, dst);
                let _ = fs::remove_file(&tmp_path);
                return Err(IoSafeError::WriteFailed(err));
            }
            let _ = fs::remove_file(&bak_path);
        } else {
            let _ = fs::remove_file(&tmp_path);
            return Err(IoSafeError::WriteFailed(direct_err));
        }
    }

    #[cfg(not(windows))]
    if let Err(err) = rename_with_retry(&tmp_path, dst) {
        let _ = fs::remove_file(&tmp_path);
        return Err(IoSafeError::WriteFailed(err));
    }

    Ok(())
}

/// Applies original file timestamps (modified, accessed, and Windows creation time) to `file`.
fn apply_preserved_timestamps(file: &fs::File, src_meta: &fs::Metadata) {
    #[cfg(windows)]
    use std::os::windows::fs::FileTimesExt;

    let mut times = FileTimes::new();
    let mut has_any = false;

    if let Ok(mtime) = src_meta.modified() {
        times = times.set_modified(mtime);
        has_any = true;
    }
    if let Ok(atime) = src_meta.accessed() {
        times = times.set_accessed(atime);
        has_any = true;
    }
    #[cfg(windows)]
    if let Ok(ctime) = src_meta.created() {
        times = times.set_created(ctime);
        has_any = true;
    }

    if has_any {
        let _ = file.set_times(times);
    }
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
