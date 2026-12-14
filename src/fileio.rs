//! Reading and writing files in quill.
//!
//! This module is responsible for:
//! - opening a file, detecting its encoding and line endings, and
//!   returning text normalized to `\n` for the editor buffer;
//! - saving back in the original format, with an atomic write
//!   (temp file in the same directory + `rename`), an optional
//!   backup, and preserved permissions;
//! - path and size helpers used by the interface
//!   (`~`, human-readable sizes, etc.).
//!
//! Binary files are not opened: [`load_file`] returns an
//! `InvalidData` error with a message the interface can show
//! directly to the user.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

use crate::encoding::{self, Encoding, Eol};

/// Result of opening a file: text ready for the buffer plus the
/// metadata needed to save it back in the same format later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedFile {
    /// Decoded text, with line endings normalized to `\n`.
    pub text: String,
    /// Encoding detected in the file.
    pub encoding: Encoding,
    /// Predominant line ending detected.
    pub eol: Eol,
    /// Size of the file on disk, in bytes.
    pub size_bytes: u64,
    /// True if the file is marked read-only.
    pub readonly: bool,
}

/// Opens `path`, detects encoding/line endings, and returns the text.
///
/// Errors: the usual I/O ones (does not exist, no permission) and
/// `InvalidData` if the content looks binary -- opening a binary file
/// in a text editor would only corrupt it on save.
pub fn load_file(path: &Path) -> io::Result<LoadedFile> {
    let metadata = fs::metadata(path)?;
    let bytes = fs::read(path)?;
    let enc = encoding::detect_encoding(&bytes);
    if encoding::is_binary(&bytes) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "the file {} appears to be binary and cannot be edited as text",
                path.display()
            ),
        ));
    }
    let decoded = encoding::decode(&bytes, enc);
    let eol = encoding::detect_eol(&decoded);
    Ok(LoadedFile {
        text: encoding::normalize_eol(&decoded),
        encoding: enc,
        eol,
        size_bytes: metadata.len(),
        readonly: metadata.permissions().readonly(),
    })
}

/// Counter for unique temp names within the process.
static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Builds the path of the temp file used for the atomic write.
///
/// It lives in the same directory as the destination (required for the
/// `rename` to be atomic, without crossing filesystems) and is hidden,
/// carrying the file name, the PID, and a counter so simultaneous saves
/// do not collide.
fn temp_path_for(path: &Path) -> PathBuf {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "unnamed".to_string());
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".{name}.quill-tmp-{}-{seq}", std::process::id()))
}

/// Backup path for `path`: the name with a `.bak` suffix.
///
/// If a `.bak` already exists, uses a trailing `~` (`file.txt~`), in
/// the style of classic editors, to avoid stacking `.bak.bak`.
pub fn backup_path(path: &Path) -> PathBuf {
    let mut bak = path.as_os_str().to_os_string();
    bak.push(".bak");
    let bak = PathBuf::from(bak);
    if bak.exists() {
        let mut tilde = path.as_os_str().to_os_string();
        tilde.push("~");
        PathBuf::from(tilde)
    } else {
        bak
    }
}

/// Saves `text` to `path` in the given encoding and line ending.
///
/// - Converts the line endings of `text` (internal `\n` format) to
///   `eol` and encodes with `enc`, including a BOM when applicable.
/// - Atomic write: writes to a temp file in the same directory,
///   syncs (`fsync`), and renames over the destination. If anything
///   fails midway, the original file stays intact and the
///   temp file is removed.
/// - If `backup` is set and the destination already exists, copies the
///   current content to [`backup_path`] before replacing it.
/// - Preserves the existing file's permissions (including the
///   executable bit on scripts); a new file gets the OS default.
/// - Creates any missing parent directories.
pub fn save_file(path: &Path, text: &str, enc: Encoding, eol: Eol, backup: bool) -> io::Result<()> {
    ensure_parent_dir(path)?;
    let converted = encoding::convert_eol(text, eol);
    let bytes = encoding::encode(&converted, enc);

    let existing = fs::metadata(path).ok();
    if backup && existing.is_some() {
        fs::copy(path, backup_path(path))?;
    }

    let temp = temp_path_for(path);
    let result = write_and_rename(&temp, path, &bytes, existing.as_ref());
    if result.is_err() {
        // Do not leave an orphaned temp file behind on failure.
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Writes `bytes` to `temp`, adjusts permissions, and renames to `path`.
fn write_and_rename(
    temp: &Path,
    path: &Path,
    bytes: &[u8],
    existing: Option<&fs::Metadata>,
) -> io::Result<()> {
    {
        let mut file = fs::File::create(temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    if let Some(meta) = existing {
        // Keep the mode/permissions of the file being replaced.
        fs::set_permissions(temp, meta.permissions())?;
    }
    fs::rename(temp, path)
}

/// Time of the last modification of `path`, if it can be known.
pub fn file_modified_time(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok().and_then(|m| m.modified().ok())
}

/// True if `path` was modified after `since`.
///
/// Used to warn that "the file changed on disk" before overwriting
/// another program's work. If the metadata cannot be read
/// (file deleted, for example), returns `false`: the caller handles
/// the absence at save time.
pub fn has_changed_on_disk(path: &Path, since: SystemTime) -> bool {
    match file_modified_time(path) {
        Some(modified) => modified > since,
        None => false,
    }
}

/// Formats a size in bytes for display: `"512 B"`,
/// `"1.2 KB"`, `"3.4 MB"` (decimal point, base 1024).
///
/// Values below 1 KB come out as integers; the rest with one decimal
/// place, omitted when it is zero (`"2 KB"`, not `"2.0 KB"`).
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    // Round to one decimal place before deciding whether it disappears,
    // so 1.96 KB becomes "2 KB" and not "2.0 KB".
    let rounded = (value * 10.0).round() / 10.0;
    if (rounded.fract()).abs() < f64::EPSILON {
        format!("{} {}", rounded as u64, UNITS[unit])
    } else {
        format!("{:.1} {}", rounded, UNITS[unit])
    }
}

/// Expands `~` and `~/...` to the user's home directory.
///
/// `~other-user` is not expanded (that would require consulting the
/// user database); it is returned as is. With no `HOME` set, it is also
/// returned as is, rather than inventing a path.
pub fn expand_tilde(path: &str) -> PathBuf {
    expand_tilde_with_home(path, std::env::var_os("HOME").map(PathBuf::from).as_deref())
}

/// Version of [`expand_tilde`] with an explicit `HOME` (testable
/// without touching the process environment variables).
pub fn expand_tilde_with_home(path: &str, home: Option<&Path>) -> PathBuf {
    if path == "~" {
        if let Some(home) = home {
            return home.to_path_buf();
        }
    } else if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = home {
            return home.join(rest);
        }
    }
    PathBuf::from(path)
}

/// Shortens `path` by replacing the home directory prefix with `~`.
///
/// The inverse of [`expand_tilde`], for showing short paths in the
/// title bar: `/home/ana/project/main.rs` becomes
/// `~/project/main.rs`. Paths outside `HOME` are returned unchanged.
pub fn shorten_home(path: &Path) -> String {
    shorten_home_with_home(path, std::env::var_os("HOME").map(PathBuf::from).as_deref())
}

/// Version of [`shorten_home`] with an explicit `HOME` (testable).
pub fn shorten_home_with_home(path: &Path, home: Option<&Path>) -> String {
    if let Some(home) = home {
        if path == home {
            return "~".to_string();
        }
        if let Ok(rest) = path.strip_prefix(home) {
            return format!("~/{}", rest.display());
        }
    }
    path.display().to_string()
}

/// Ensures the parent directory of `path` exists, creating it if needed.
///
/// A path with no parent (a bare name, relative to the current directory)
/// counts as ready. Permission errors and the like bubble up as `io::Error`.
pub fn ensure_parent_dir(path: &Path) -> io::Result<()> {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => fs::create_dir_all(parent),
        _ => Ok(()),
    }
}

/// True if `path` exists and is marked read-only.
pub fn is_readonly(path: &Path) -> bool {
    fs::metadata(path)
        .map(|m| m.permissions().readonly())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Unique temp directory per test (PID + name + counter).
    fn temp_dir(tag: &str) -> PathBuf {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "quill-fileio-{}-{tag}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn saves_and_loads_utf8_with_accents() {
        let dir = temp_dir("utf8");
        let path = dir.join("notes.txt");
        save_file(&path, "caf\u{00e9}\nna\u{00ef}ve\n", Encoding::Utf8, Eol::Lf, false).unwrap();
        let loaded = load_file(&path).unwrap();
        assert_eq!(loaded.text, "caf\u{00e9}\nna\u{00ef}ve\n");
        assert_eq!(loaded.encoding, Encoding::Utf8);
        assert_eq!(loaded.eol, Eol::Lf);
        assert_eq!(loaded.size_bytes, fs::metadata(&path).unwrap().len());
        assert!(!loaded.readonly);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn round_trip_latin1_and_crlf() {
        let dir = temp_dir("latin1");
        let path = dir.join("legacy.txt");
        fs::write(&path, b"caf\xe9\r\nna\xefve\r\n").unwrap();
        let loaded = load_file(&path).unwrap();
        assert_eq!(loaded.encoding, Encoding::Latin1);
        assert_eq!(loaded.eol, Eol::CrLf);
        assert_eq!(loaded.text, "caf\u{00e9}\nna\u{00ef}ve\n");
        // Saving back in the same format reproduces the original bytes.
        save_file(&path, &loaded.text, loaded.encoding, loaded.eol, false).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"caf\xe9\r\nna\xefve\r\n".to_vec());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn round_trip_utf16le_with_emoji() {
        let dir = temp_dir("utf16");
        let path = dir.join("windows.txt");
        save_file(&path, "party \u{1f389}\n", Encoding::Utf16Le, Eol::CrLf, false).unwrap();
        let loaded = load_file(&path).unwrap();
        assert_eq!(loaded.encoding, Encoding::Utf16Le);
        assert_eq!(loaded.eol, Eol::CrLf);
        assert_eq!(loaded.text, "party \u{1f389}\n");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn binary_is_refused_with_message() {
        let dir = temp_dir("binary");
        let path = dir.join("program.bin");
        fs::write(&path, [0x7F, b'E', b'L', b'F', 0, 1, 2, 0, 3]).unwrap();
        let err = load_file(&path).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("binary"), "message: {err}");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn backup_preserves_previous_content() {
        let dir = temp_dir("backup");
        let path = dir.join("doc.txt");
        save_file(&path, "version 1\n", Encoding::Utf8, Eol::Lf, false).unwrap();
        save_file(&path, "version 2\n", Encoding::Utf8, Eol::Lf, true).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "version 2\n");
        let bak = dir.join("doc.txt.bak");
        assert_eq!(fs::read_to_string(&bak).unwrap(), "version 1\n");
        // A second backup with an existing .bak goes to the ~ suffix.
        save_file(&path, "version 3\n", Encoding::Utf8, Eol::Lf, true).unwrap();
        assert_eq!(fs::read_to_string(dir.join("doc.txt~")).unwrap(), "version 2\n");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn atomic_write_leaves_no_temp_file() {
        let dir = temp_dir("atomic");
        let path = dir.join("file.txt");
        save_file(&path, "content\n", Encoding::Utf8, Eol::Lf, false).unwrap();
        let names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["file.txt".to_string()]);
        fs::remove_dir_all(&dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn preserves_permissions_when_saving() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("permissions");
        let path = dir.join("script.sh");
        fs::write(&path, "#!/bin/sh\necho hi\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        save_file(&path, "#!/bin/sh\necho bye\n", Encoding::Utf8, Eol::Lf, false).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn creates_parent_directories_when_saving() {
        let dir = temp_dir("parents");
        let path = dir.join("a/b/c/deep.txt");
        save_file(&path, "deep\n", Encoding::Utf8, Eol::Lf, false).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "deep\n");
        ensure_parent_dir(Path::new("loose.txt")).unwrap();
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn detects_change_on_disk() {
        let dir = temp_dir("change");
        let path = dir.join("live.txt");
        fs::write(&path, "one\n").unwrap();
        let before = file_modified_time(&path).unwrap();
        assert!(!has_changed_on_disk(&path, before));
        // A moment well in the past: any file is "newer".
        let past = before - Duration::from_secs(3600);
        assert!(has_changed_on_disk(&path, past));
        assert_eq!(file_modified_time(&dir.join("missing.txt")), None);
        assert!(!has_changed_on_disk(&dir.join("missing.txt"), before));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn human_size_format() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1023), "1023 B");
        assert_eq!(human_size(1024), "1 KB");
        assert_eq!(human_size(1229), "1.2 KB"); // 1.2001... KB
        assert_eq!(human_size(1536), "1.5 KB");
        assert_eq!(human_size(1024 * 1024), "1 MB");
        assert_eq!(human_size(3_670_016), "3.5 MB"); // exactly 3.5 MiB
        assert_eq!(human_size(1024 * 1024 * 1024), "1 GB");
    }

    #[test]
    fn tilde_expands_and_shortens() {
        let home = Path::new("/home/ana");
        assert_eq!(expand_tilde_with_home("~", Some(home)), home);
        assert_eq!(
            expand_tilde_with_home("~/project/main.rs", Some(home)),
            PathBuf::from("/home/ana/project/main.rs")
        );
        assert_eq!(
            expand_tilde_with_home("/etc/hosts", Some(home)),
            PathBuf::from("/etc/hosts")
        );
        assert_eq!(
            expand_tilde_with_home("~other/folder", Some(home)),
            PathBuf::from("~other/folder")
        );
        assert_eq!(expand_tilde_with_home("~/x", None), PathBuf::from("~/x"));
        assert_eq!(shorten_home_with_home(home, Some(home)), "~");
        assert_eq!(
            shorten_home_with_home(Path::new("/home/ana/project/main.rs"), Some(home)),
            "~/project/main.rs"
        );
        assert_eq!(
            shorten_home_with_home(Path::new("/etc/hosts"), Some(home)),
            "/etc/hosts"
        );
        // A similar prefix does not count: /home/anabel is not /home/ana.
        assert_eq!(
            shorten_home_with_home(Path::new("/home/anabel/x"), Some(home)),
            "/home/anabel/x"
        );
    }
}
