//! Project view: listing files, directory tree, and search.
//!
//! Feeds the side panel, the quick-open fuzzy finder, and whole-project
//! search. Scanning rules, so as not to flood the interface or disk:
//! - version-control and build directories are ignored
//!   (`.git`, `target`, `node_modules`, `__pycache__`, etc.);
//! - hidden files and directories (starting with `.`) are ignored,
//!   EXCEPT common config files people edit day to day: `.gitignore`,
//!   `.editorconfig`, `.rustfmt.toml`, and similar
//!   (list in [`COMMON_CONFIG_FILES`]);
//! - symlinks to directories are not followed, to avoid cycles;
//!   symlinks to files are included normally;
//! - everything comes out sorted, so display is stable between opens.

use std::fs;
use std::path::{Path, PathBuf};

use crate::encoding;

/// Directories always ignored when scanning the project.
pub const IGNORED_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "target",
    "node_modules",
    "__pycache__",
    ".venv",
    "venv",
    ".idea",
    ".vscode",
    ".next",
    "dist",
    "build",
    ".cache",
];

/// Hidden files that show up anyway: hand-edited configuration.
/// Any other name starting with `.` stays out.
pub const COMMON_CONFIG_FILES: &[&str] = &[
    ".gitignore",
    ".gitattributes",
    ".editorconfig",
    ".env.sample",
    ".rustfmt.toml",
    ".clippy.toml",
    ".prettierrc",
    ".eslintrc",
    ".babelrc",
    ".dockerignore",
    ".npmrc",
];

/// Markers that identify a project root.
pub const PROJECT_MARKERS: &[&str] = &[
    ".git",
    "Cargo.toml",
    "package.json",
    "pyproject.toml",
    "Makefile",
    "go.mod",
    "composer.json",
    ".hg",
];

/// Maximum file size examined by project search.
const GREP_MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// One directory-tree item (file or folder).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntryInfo {
    /// Full path of the item.
    pub path: PathBuf,
    /// Just the final name (`main.rs`, `src`...).
    pub name: String,
    /// True if it is a directory.
    pub is_dir: bool,
    /// Size in bytes (0 for directories).
    pub size: u64,
    /// Depth below the root: direct children have depth 1.
    pub depth: usize,
}

/// One match found by project search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrepHit {
    /// File where the match is.
    pub path: PathBuf,
    /// Line, counting from 1.
    pub line: usize,
    /// Column in characters, counting from 1.
    pub col: usize,
    /// Text of the whole line (without the line break).
    pub text: String,
}

/// True if `name` is hidden (starts with `.`, but is not `.`/`..`).
fn is_hidden(name: &str) -> bool {
    name.starts_with('.') && name.len() > 1
}

/// Says whether a name should stay out of the scan.
///
/// `is_dir` matters: `target` as a plain file shows up; as a build
/// directory, it disappears. Config files from the
/// [`COMMON_CONFIG_FILES`] list show up even though they are hidden.
pub fn is_ignored(name: &str, is_dir: bool) -> bool {
    if is_dir && IGNORED_DIRS.contains(&name) {
        return true;
    }
    if is_hidden(name) {
        if !is_dir && COMMON_CONFIG_FILES.contains(&name) {
            return false;
        }
        return true;
    }
    false
}

/// Entries of a directory, already filtered and sorted.
///
/// Directories first, then files, each group in case-insensitive
/// alphabetical order. An unreadable directory (permissions, removed
/// midway) yields an empty list, no error: the tree is a visual aid
/// and must not take the editor down.
fn sorted_entries(dir: &Path) -> Vec<(PathBuf, String, bool, u64)> {
    let mut entries = Vec::new();
    let read = match fs::read_dir(dir) {
        Ok(read) => read,
        Err(_) => return entries,
    };
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let file_type = match entry.file_type() {
            Ok(ft) => ft,
            Err(_) => continue,
        };
        // A link to a directory is not followed (cycles); the link
        // itself is also left out, so the tree shows no shortcuts.
        if file_type.is_symlink() {
            match fs::metadata(entry.path()) {
                Ok(meta) if meta.is_file() => {}
                _ => continue,
            }
        }
        let is_dir = file_type.is_dir();
        if is_ignored(&name, is_dir) {
            continue;
        }
        let size = if is_dir {
            0
        } else {
            entry.metadata().map(|m| m.len()).unwrap_or(0)
        };
        entries.push((entry.path(), name, is_dir, size));
    }
    entries.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
            .then_with(|| a.1.cmp(&b.1))
    });
    entries
}

/// Recursively lists the files under `root`, sorted by path.
///
/// `max_depth` is how many levels below the root to descend: 1 lists
/// only direct files, 2 includes those in immediate subfolders, and so
/// on; 0 lists nothing. `max_files` caps the list (protection against
/// giant projects); 0 means no practical limit here — the caller passes
/// the ceiling the interface can handle.
pub fn list_files(root: &Path, max_depth: usize, max_files: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if max_depth == 0 {
        return out;
    }
    collect_files(root, 1, max_depth, max_files, &mut out);
    out.sort();
    out.truncate(if max_files == 0 { usize::MAX } else { max_files });
    out
}

/// Recursive step of [`list_files`]; `depth` is `dir`'s level.
fn collect_files(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    max_files: usize,
    out: &mut Vec<PathBuf>,
) {
    if depth > max_depth {
        return;
    }
    for (path, _name, is_dir, _size) in sorted_entries(dir) {
        if max_files != 0 && out.len() >= max_files {
            return;
        }
        if is_dir {
            collect_files(&path, depth + 1, max_depth, max_files, out);
        } else {
            out.push(path);
        }
    }
}

/// Builds `root`'s tree as a flat list with depths.
///
/// The order is side-panel display order: each directory is followed
/// immediately by its children (recursive), directories before files
/// at each level. `max_depth` follows the same convention as
/// [`list_files`]: direct children have depth 1.
pub fn directory_tree(root: &Path, max_depth: usize) -> Vec<DirEntryInfo> {
    let mut out = Vec::new();
    if max_depth > 0 {
        collect_tree(root, 1, max_depth, &mut out);
    }
    out
}

/// Recursive step of [`directory_tree`].
fn collect_tree(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<DirEntryInfo>) {
    if depth > max_depth {
        return;
    }
    for (path, name, is_dir, size) in sorted_entries(dir) {
        out.push(DirEntryInfo {
            path: path.clone(),
            name,
            is_dir,
            size,
            depth,
        });
        if is_dir {
            collect_tree(&path, depth + 1, max_depth, out);
        }
    }
}

/// Searches for `pattern` (literal text, not regex) in project files.
///
/// Scans the [`list_files`] files at a generous depth, skips binaries
/// and files over 2 MiB, and returns at most `max_hits` matches
/// (0 = no limit). Each match becomes a [`GrepHit`], including several
/// on the same line. With `case_sensitive` false, comparison ignores
/// case in a simple Unicode way (via `to_lowercase`). An empty pattern
/// finds nothing, rather than "everything".
pub fn grep_files(
    root: &Path,
    pattern: &str,
    case_sensitive: bool,
    max_hits: usize,
) -> Vec<GrepHit> {
    let mut hits = Vec::new();
    if pattern.is_empty() {
        return hits;
    }
    let needle = if case_sensitive {
        pattern.to_string()
    } else {
        pattern.to_lowercase()
    };
    // Cap on examined files: project search must not freeze the
    // editor scanning a whole monorepo without limit.
    for path in list_files(root, 32, 10_000) {
        if max_hits != 0 && hits.len() >= max_hits {
            break;
        }
        grep_one_file(&path, &needle, case_sensitive, max_hits, &mut hits);
    }
    hits
}

/// Searches for the pattern in a single file, accumulating into `hits`.
fn grep_one_file(
    path: &Path,
    needle: &str,
    case_sensitive: bool,
    max_hits: usize,
    hits: &mut Vec<GrepHit>,
) {
    let metadata = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(_) => return,
    };
    if metadata.len() > GREP_MAX_FILE_BYTES {
        return;
    }
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(_) => return,
    };
    if encoding::is_binary(&bytes) {
        return;
    }
    // Decode in the detected encoding: an accented Latin-1 file must
    // be found when searching for the accented text.
    let text = encoding::decode(&bytes, encoding::detect_encoding(&bytes));
    for (index, line) in text.lines().enumerate() {
        let haystack = if case_sensitive {
            line.to_string()
        } else {
            line.to_lowercase()
        };
        let mut from = 0;
        while let Some(found) = haystack[from..].find(needle) {
            let byte_col = from + found;
            // Column in characters (1-based), not bytes: with accents
            // before the match, byte and character positions diverge.
            let col = haystack[..byte_col].chars().count() + 1;
            hits.push(GrepHit {
                path: path.to_path_buf(),
                line: index + 1,
                col,
                text: truncate_line(line),
            });
            if max_hits != 0 && hits.len() >= max_hits {
                return;
            }
            from = byte_col + needle.len().max(1);
        }
    }
}

/// Truncates absurdly long (minified) lines for display.
fn truncate_line(line: &str) -> String {
    const MAX_CHARS: usize = 500;
    if line.chars().count() <= MAX_CHARS {
        line.to_string()
    } else {
        let mut cut: String = line.chars().take(MAX_CHARS).collect();
        cut.push('…');
        cut
    }
}

/// Finds the project root from `start`, walking up directories.
///
/// Looks for any [`PROJECT_MARKERS`] marker (`.git`, `Cargo.toml`,
/// `package.json`, `pyproject.toml`, `Makefile`...). If `start` is a
/// file, starts from its directory. If no marker appears up to the
/// file-system root, returns the starting directory itself — the
/// editor keeps working, just without a notion of project.
pub fn find_project_root(start: &Path) -> PathBuf {
    let start_dir = if start.is_file() {
        start.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| start.to_path_buf())
    } else {
        start.to_path_buf()
    };
    let mut current: Option<&Path> = Some(&start_dir);
    while let Some(dir) = current {
        if PROJECT_MARKERS.iter().any(|marker| dir.join(marker).exists()) {
            return dir.to_path_buf();
        }
        current = dir.parent();
    }
    start_dir
}

/// Shows `path` relative to `root`, for lists and short titles.
///
/// If `path` is not under `root`, returns the path as-is.
/// `root` itself becomes `"."`.
pub fn relative_display(path: &Path, root: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(rest) if rest.as_os_str().is_empty() => ".".to_string(),
        Ok(rest) => rest.display().to_string(),
        Err(_) => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    /// Creates a temporary project tree and returns the root.
    fn temp_project(tag: &str) -> PathBuf {
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "quill-workspace-{}-{tag}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src/inner")).unwrap();
        fs::create_dir_all(root.join("target/debug")).unwrap();
        fs::create_dir_all(root.join("node_modules/package")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join("Cargo.toml"), "[package]\nname = \"example\"\n").unwrap();
        fs::write(root.join("README.md"), "# Example\nheart of the project\n").unwrap();
        fs::write(root.join(".gitignore"), "/target\n").unwrap();
        fs::write(root.join(".hidden-file"), "do not show\n").unwrap();
        fs::write(
            root.join("src/main.rs"),
            "fn main() {\n    println!(\"heart\");\n}\n",
        )
        .unwrap();
        fs::write(root.join("src/inner/util.rs"), "pub fn help() {}\n").unwrap();
        fs::write(root.join("target/debug/example"), [0x7F, b'E', b'L', b'F', 0, 1]).unwrap();
        fs::write(root.join("node_modules/package/index.js"), "heart\n").unwrap();
        fs::write(root.join(".git/config"), "heart\n").unwrap();
        root
    }

    fn names(paths: &[PathBuf], root: &Path) -> Vec<String> {
        paths.iter().map(|p| relative_display(p, root)).collect()
    }

    #[test]
    fn lists_files_ignoring_build_and_hidden() {
        let root = temp_project("list");
        let files = list_files(&root, 10, 0);
        assert_eq!(
            names(&files, &root),
            vec![
                ".gitignore",
                "Cargo.toml",
                "README.md",
                "src/inner/util.rs",
                "src/main.rs",
            ]
        );
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn list_respects_depth_and_limit() {
        let root = temp_project("depth");
        assert!(list_files(&root, 0, 0).is_empty());
        let shallow = list_files(&root, 1, 0);
        assert_eq!(names(&shallow, &root), vec![".gitignore", "Cargo.toml", "README.md"]);
        let two = list_files(&root, 2, 0);
        assert!(names(&two, &root).contains(&"src/main.rs".to_string()));
        assert!(!names(&two, &root).contains(&"src/inner/util.rs".to_string()));
        assert_eq!(list_files(&root, 10, 2).len(), 2);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn tree_with_depths_and_order() {
        let root = temp_project("tree");
        let tree = directory_tree(&root, 3);
        let summary: Vec<(String, bool, usize)> =
            tree.iter().map(|e| (e.name.clone(), e.is_dir, e.depth)).collect();
        assert_eq!(
            summary,
            vec![
                ("src".to_string(), true, 1),
                ("inner".to_string(), true, 2),
                ("util.rs".to_string(), false, 3),
                ("main.rs".to_string(), false, 2),
                (".gitignore".to_string(), false, 1),
                ("Cargo.toml".to_string(), false, 1),
                ("README.md".to_string(), false, 1),
            ]
        );
        let readme = tree.iter().find(|e| e.name == "README.md").unwrap();
        assert!(readme.size > 0);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn grep_finds_with_line_and_column() {
        let root = temp_project("grep");
        let hits = grep_files(&root, "heart", true, 0);
        // README and main.rs; node_modules and .git stay out.
        assert_eq!(hits.len(), 2);
        let in_readme = hits.iter().find(|h| h.path.ends_with("README.md")).unwrap();
        assert_eq!((in_readme.line, in_readme.col), (2, 1));
        let in_main = hits.iter().find(|h| h.path.ends_with("main.rs")).unwrap();
        assert_eq!(in_main.line, 2);
        // Column in characters: '    println!("' has 14 characters.
        assert_eq!(in_main.col, 15);
        assert!(in_main.text.contains("heart"));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn grep_case_insensitive_and_with_limit() {
        let root = temp_project("grep-case");
        assert_eq!(grep_files(&root, "HEART", false, 0).len(), 2);
        assert_eq!(grep_files(&root, "HEART", true, 0).len(), 0);
        assert_eq!(grep_files(&root, "heart", true, 1).len(), 1);
        assert!(grep_files(&root, "", true, 0).is_empty());
        assert!(grep_files(&root, "nonexistent", true, 0).is_empty());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn grep_several_matches_on_the_same_line() {
        let root = temp_project("grep-many");
        fs::write(root.join("repeated.txt"), "sun sun sun\n").unwrap();
        let hits = grep_files(&root, "sun", true, 0);
        let cols: Vec<usize> = hits.iter().map(|h| h.col).collect();
        assert_eq!(cols, vec![1, 5, 9]);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn finds_project_root_walking_up() {
        let root = temp_project("root");
        assert_eq!(find_project_root(&root.join("src/inner")), root);
        assert_eq!(find_project_root(&root.join("src/main.rs")), root);
        assert_eq!(find_project_root(&root), root);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn without_marker_returns_the_starting_point() {
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let loose = std::env::temp_dir().join(format!(
            "quill-loose-{}-{seq}/folder",
            std::process::id()
        ));
        fs::create_dir_all(&loose).unwrap();
        // Could /tmp have a marker by chance? It should not; but if it
        // does, the result would be an ancestor — accept either so the
        // test does not depend on the environment.
        let found = find_project_root(&loose);
        assert!(found == loose || loose.starts_with(&found));
        fs::remove_dir_all(loose.parent().unwrap()).ok();
    }

    #[test]
    fn relative_display_cases() {
        let root = Path::new("/home/user/project");
        assert_eq!(
            relative_display(Path::new("/home/user/project/src/main.rs"), root),
            "src/main.rs"
        );
        assert_eq!(relative_display(root, root), ".");
        assert_eq!(
            relative_display(Path::new("/etc/hosts"), root),
            "/etc/hosts"
        );
    }

    #[test]
    fn ignore_rules() {
        assert!(is_ignored(".git", true));
        assert!(is_ignored("target", true));
        assert!(is_ignored("node_modules", true));
        assert!(!is_ignored("target", false)); // a file named target shows up
        assert!(is_ignored(".hidden-file", false));
        assert!(is_ignored(".hidden", true));
        assert!(!is_ignored(".gitignore", false));
        assert!(!is_ignored(".editorconfig", false));
        assert!(!is_ignored("main.rs", false));
    }
}
