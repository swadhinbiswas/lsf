use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::cli::Args;
use crate::git::{self, GitRepo, GitStatus};

/// Which timestamp a listing should display/sort by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeKind {
    Modified,
    Accessed,
    Changed,
}

/// (device, inode) pair used to detect symlink loops.
pub type VisitedSet = HashSet<(u64, u64)>;

/// Represents a single file/directory entry with all metadata needed for display.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub is_executable: bool,
    pub is_hidden: bool,
    pub is_pipe: bool,
    pub is_socket: bool,
    pub is_block_device: bool,
    pub is_char_device: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub accessed: Option<SystemTime>,
    pub created: Option<SystemTime>,
    pub changed: Option<SystemTime>,
    pub mode: u32,
    pub nlink: u64,
    pub uid: u32,
    pub gid: u32,
    pub blocks: u64,
    pub inode: u64,
    pub dev: u64,
    pub symlink_target: Option<String>,
    pub extension: String,
    pub git_status: Option<GitStatus>,
}

impl FileEntry {
    /// Create a FileEntry from a path, reading metadata.
    pub fn from_path(path: &Path, follow_symlinks: bool) -> std::io::Result<Self> {
        let symlink_meta = fs::symlink_metadata(path)?;
        let is_symlink = symlink_meta.file_type().is_symlink();

        let meta = if follow_symlinks && is_symlink {
            fs::metadata(path).unwrap_or_else(|_| symlink_meta.clone())
        } else {
            symlink_meta.clone()
        };

        let file_type = meta.file_type();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());

        let is_dir = file_type.is_dir();
        let is_executable = !is_dir && (meta.permissions().mode() & 0o111 != 0);
        let is_hidden = name.starts_with('.');
        let is_pipe = file_type.is_fifo();
        let is_socket = file_type.is_socket();
        let is_block_device = file_type.is_block_device();
        let is_char_device = file_type.is_char_device();

        let symlink_target = if is_symlink {
            fs::read_link(path)
                .ok()
                .map(|t| t.to_string_lossy().into_owned())
        } else {
            None
        };

        let extension = path
            .extension()
            .map(|e| e.to_string_lossy().into_owned())
            .unwrap_or_default();

        Ok(FileEntry {
            name,
            path: path.to_path_buf(),
            is_dir,
            is_symlink,
            is_executable,
            is_hidden,
            is_pipe,
            is_socket,
            is_block_device,
            is_char_device,
            size: meta.len(),
            modified: meta.modified().ok(),
            accessed: meta.accessed().ok(),
            created: meta.created().ok(),
            changed: system_time_from_secs(meta.ctime()),
            mode: meta.mode(),
            nlink: meta.nlink(),
            uid: meta.uid(),
            gid: meta.gid(),
            blocks: meta.blocks(),
            inode: meta.ino(),
            dev: meta.dev(),
            symlink_target,
            extension,
            git_status: None,
        })
    }

    /// The timestamp selected for display/sorting.
    pub fn time_of(&self, kind: TimeKind) -> Option<SystemTime> {
        match kind {
            TimeKind::Modified => self.modified,
            TimeKind::Accessed => self.accessed,
            TimeKind::Changed => self.changed,
        }
    }

    /// Create synthetic . and .. entries for a directory
    pub fn dot_entries(dir: &Path) -> Vec<FileEntry> {
        let mut entries = Vec::with_capacity(2);

        // "."
        if let Ok(mut entry) = FileEntry::from_path(dir, false) {
            entry.name = ".".to_string();
            entries.push(entry);
        }

        // ".."
        let parent = dir.parent().unwrap_or(dir);
        if let Ok(mut entry) = FileEntry::from_path(parent, false) {
            entry.name = "..".to_string();
            entries.push(entry);
        }

        entries
    }
}

fn system_time_from_secs(secs: i64) -> Option<SystemTime> {
    if secs < 0 {
        return None;
    }
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(secs as u64))
}

impl Args {
    /// The selected timestamp kind (-c wins over -u).
    pub fn time_kind(&self) -> TimeKind {
        if self.change_time {
            TimeKind::Changed
        } else if self.access_time {
            TimeKind::Accessed
        } else {
            TimeKind::Modified
        }
    }
}

/// Read directory entries, filtered according to the arguments.
pub fn read_directory(dir: &Path, args: &Args) -> std::io::Result<Vec<FileEntry>> {
    let mut entries = Vec::new();

    // Add . and .. if requested
    if args.show_dot_dirs() {
        entries.extend(FileEntry::dot_entries(dir));
    }

    let follow_symlinks = args.dereference;

    let rd = fs::read_dir(dir)?;
    for entry_result in rd {
        let entry = match entry_result {
            Ok(e) => e,
            Err(_) => continue,
        };

        let name = entry.file_name().to_string_lossy().into_owned();

        // Skip hidden files unless requested
        if name.starts_with('.') && !args.show_hidden() {
            continue;
        }

        // Skip backup files if requested
        if args.ignore_backups && name.ends_with('~') {
            continue;
        }

        // Skip files matching ignore patterns
        if args
            .ignore_pattern
            .iter()
            .any(|pattern| matches_glob_simple(&name, pattern))
        {
            continue;
        }

        // Skip files matching hide patterns (unless -a or -A)
        if !args.show_hidden()
            && args
                .hide_pattern
                .iter()
                .any(|pattern| matches_glob_simple(&name, pattern))
        {
            continue;
        }

        let path = entry.path();
        match FileEntry::from_path(&path, follow_symlinks) {
            Ok(fe) => entries.push(fe),
            Err(_) => {
                // If we can't read metadata, create a minimal entry
                entries.push(FileEntry {
                    name,
                    path,
                    is_dir: false,
                    is_symlink: false,
                    is_executable: false,
                    is_hidden: true,
                    is_pipe: false,
                    is_socket: false,
                    is_block_device: false,
                    is_char_device: false,
                    size: 0,
                    modified: None,
                    accessed: None,
                    created: None,
                    changed: None,
                    mode: 0,
                    nlink: 0,
                    uid: 0,
                    gid: 0,
                    blocks: 0,
                    inode: 0,
                    dev: 0,
                    symlink_target: None,
                    extension: String::new(),
                    git_status: None,
                });
            }
        }
    }

    Ok(entries)
}

/// Apply git status information to a list of file entries.
pub fn apply_git_status(entries: &mut [FileEntry], git_repo: &GitRepo) {
    for entry in entries.iter_mut() {
        entry.git_status = Some(git_repo.status_for(&entry.path));
    }
}

/// Load git status for a directory if --git is enabled.
#[allow(dead_code)]
pub fn load_git_for_dir(dir: &Path, show_git: bool) -> Option<GitRepo> {
    if !show_git {
        return None;
    }
    git::load_git_status(dir)
}

pub fn sort_entries(entries: &mut [FileEntry], args: &Args) {
    if args.no_sort() {
        return;
    }

    let rev = args.reverse;
    let ord = |o: std::cmp::Ordering| if rev { o.reverse() } else { o };

    // Determine the primary sort
    if args.sort_size {
        entries.sort_by(|a, b| ord(b.size.cmp(&a.size)));
    } else if args.sort_time {
        entries.sort_by(|a, b| {
            let ta = a
                .time_of(args.time_kind())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let tb = b
                .time_of(args.time_kind())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            ord(tb.cmp(&ta))
        });
    } else if args.sort_extension {
        entries.sort_by(|a, b| {
            let ea = a.extension.to_lowercase();
            let eb = b.extension.to_lowercase();
            ord(ea
                .cmp(&eb)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())))
        });
    } else if args.version_sort {
        entries.sort_by(|a, b| ord(version_compare(&a.name, &b.name)));
    } else {
        entries.sort_by(|a, b| ord(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    }

    // Group directories first; stable so it preserves the primary order within groups.
    if args.group_directories_first {
        entries.sort_by_key(|b| std::cmp::Reverse(b.is_dir));
    }
}

/// Recursive byte total for a directory tree (symlinks are not followed).
pub fn dir_size(path: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(p) = stack.pop() {
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_dir() {
            if let Ok(rd) = fs::read_dir(&p) {
                for e in rd.flatten() {
                    stack.push(e.path());
                }
            }
        } else {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

/// Simple glob matching (supports * and ? wildcards)
fn matches_glob_simple(name: &str, pattern: &str) -> bool {
    let mut name_chars = name.chars().peekable();
    let mut pat_chars = pattern.chars().peekable();

    fn matches_inner(
        name: &mut std::iter::Peekable<std::str::Chars>,
        pat: &mut std::iter::Peekable<std::str::Chars>,
    ) -> bool {
        loop {
            match (pat.peek().copied(), name.peek().copied()) {
                (None, None) => return true,
                (None, Some(_)) => return false,
                (Some('*'), _) => {
                    pat.next();
                    if pat.peek().is_none() {
                        return true;
                    }
                    // Try matching * against zero or more chars
                    loop {
                        let mut pat_clone = pat.clone();
                        let mut name_clone = name.clone();
                        if matches_inner(&mut name_clone, &mut pat_clone) {
                            return true;
                        }
                        if name.next().is_none() {
                            return false;
                        }
                    }
                }
                (Some('?'), Some(_)) => {
                    pat.next();
                    name.next();
                }
                (Some(p), Some(n)) if p == n => {
                    pat.next();
                    name.next();
                }
                _ => return false,
            }
        }
    }

    matches_inner(&mut name_chars, &mut pat_chars)
}

/// Natural/version sort comparison
fn version_compare(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();

    loop {
        match (ai.peek(), bi.peek()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(&ac), Some(&bc)) => {
                if ac.is_ascii_digit() && bc.is_ascii_digit() {
                    // Compare numeric segments
                    let mut an = String::new();
                    let mut bn = String::new();
                    while let Some(&c) = ai.peek() {
                        if c.is_ascii_digit() {
                            an.push(c);
                            ai.next();
                        } else {
                            break;
                        }
                    }
                    while let Some(&c) = bi.peek() {
                        if c.is_ascii_digit() {
                            bn.push(c);
                            bi.next();
                        } else {
                            break;
                        }
                    }
                    let na: u64 = an.parse().unwrap_or(0);
                    let nb: u64 = bn.parse().unwrap_or(0);
                    match na.cmp(&nb) {
                        std::cmp::Ordering::Equal => continue,
                        other => return other,
                    }
                } else {
                    let al = ac.to_lowercase().next().unwrap_or(ac);
                    let bl = bc.to_lowercase().next().unwrap_or(bc);
                    match al.cmp(&bl) {
                        std::cmp::Ordering::Equal => {
                            // If lowercase-equal, compare original case
                            match ac.cmp(&bc) {
                                std::cmp::Ordering::Equal => {
                                    ai.next();
                                    bi.next();
                                }
                                other => {
                                    ai.next();
                                    bi.next();
                                    return other;
                                }
                            }
                        }
                        other => return other,
                    }
                }
            }
        }
    }
}

/// Gather entries for a single path argument.
/// If `-d` is set, lists the directory itself rather than its contents.
#[allow(dead_code)]
pub fn gather_entries(path: &Path, args: &Args) -> std::io::Result<Vec<FileEntry>> {
    let follow = args.dereference || args.dereference_command_line;

    if args.directory {
        let entry = FileEntry::from_path(path, follow)?;
        return Ok(vec![entry]);
    }

    if path.is_dir() {
        read_directory(path, args)
    } else {
        let entry = FileEntry::from_path(path, follow)?;
        Ok(vec![entry])
    }
}

/// Map of user IDs to user names (cached).
pub fn get_username(uid: u32, cache: &mut HashMap<u32, String>) -> String {
    if let Some(name) = cache.get(&uid) {
        return name.clone();
    }
    let name = uzers::get_user_by_uid(uid)
        .map(|u| u.name().to_string_lossy().into_owned())
        .unwrap_or_else(|| uid.to_string());
    cache.insert(uid, name.clone());
    name
}

/// Map of group IDs to group names (cached).
pub fn get_groupname(gid: u32, cache: &mut HashMap<u32, String>) -> String {
    if let Some(name) = cache.get(&gid) {
        return name.clone();
    }
    let name = uzers::get_group_by_gid(gid)
        .map(|g| g.name().to_string_lossy().into_owned())
        .unwrap_or_else(|| gid.to_string());
    cache.insert(gid, name.clone());
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser as _;

    #[test]
    fn glob_star_and_question() {
        assert!(matches_glob_simple("foo.txt", "*"));
        assert!(matches_glob_simple("foo.txt", "*.txt"));
        assert!(matches_glob_simple("foo.txt", "f*"));
        assert!(matches_glob_simple("foo.txt", "f?o.txt"));
        assert!(!matches_glob_simple("foo.txt", "b*"));
        assert!(!matches_glob_simple("fo.txt", "f?o.txt"));
        assert!(matches_glob_simple("", "*"));
        assert!(matches_glob_simple("a.tar.gz", "*.tar.gz"));
    }

    #[test]
    fn version_numbers_sort_naturally() {
        assert_eq!(version_compare("file2", "file10"), std::cmp::Ordering::Less);
        assert_eq!(
            version_compare("v1.9.0", "v1.10.0"),
            std::cmp::Ordering::Less
        );
        assert_eq!(version_compare("abc", "abd"), std::cmp::Ordering::Less);
        assert_eq!(version_compare("same", "same"), std::cmp::Ordering::Equal);
        // Case-insensitive primary, original case as tiebreak
        assert_eq!(version_compare("B", "a"), std::cmp::Ordering::Greater);
    }

    fn make_args() -> Args {
        Args::parse_from(["lsf"])
    }

    #[test]
    fn time_kind_selection() {
        let a = make_args();
        assert_eq!(a.time_kind(), TimeKind::Modified);
        let a = Args::parse_from(["lsf", "-u"]);
        assert_eq!(a.time_kind(), TimeKind::Accessed);
        let a = Args::parse_from(["lsf", "-c"]);
        assert_eq!(a.time_kind(), TimeKind::Changed);
        let a = Args::parse_from(["lsf", "-c", "-u"]);
        assert_eq!(a.time_kind(), TimeKind::Changed);
    }
}
