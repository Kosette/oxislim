use std::path::{Path, PathBuf};
use std::process::Command;

/// Strips the Windows extended-length UNC prefix (`\\?\`) which `explorer.exe` cannot parse.
#[cfg(target_os = "windows")]
fn clean_windows_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
}

/// Finds the nearest existing ancestor directory for graceful fallback if a file was removed.
fn nearest_existing_dir(path: &Path) -> Option<PathBuf> {
    let mut cur = if path.is_dir() {
        Some(path)
    } else {
        path.parent()
    };
    while let Some(dir) = cur {
        if dir.is_dir() {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}

/// Opens the platform's native file explorer and highlights `path` when supported.
/// Falls back to opening the nearest existing parent directory if `path` no longer exists.
pub fn reveal_in_file_manager(path: &Path) {
    if !path.exists() {
        if let Some(dir) = nearest_existing_dir(path) {
            open_directory(&dir);
        }
        return;
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;

        let cleaned = clean_windows_path(path);
        // Reject paths containing literal double quotes to prevent argument splitting in explorer.exe.
        if cleaned.contains('"') {
            if let Some(dir) = nearest_existing_dir(path) {
                open_directory(&dir);
            }
            return;
        }
        let _ = Command::new("explorer")
            .raw_arg(format!("/select,\"{cleaned}\""))
            .spawn();
    }

    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg("-R").arg(path).spawn();
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(parent) = path.parent() {
            let _ = Command::new("xdg-open").arg(parent).spawn();
        }
    }
}

/// Opens a folder directly in the platform's file explorer.
pub fn open_directory(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        let cleaned = clean_windows_path(path);
        let _ = Command::new("explorer").arg(cleaned).spawn();
    }

    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(path).spawn();
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(path).spawn();
    }
}
