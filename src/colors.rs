use std::collections::HashMap;
use std::sync::OnceLock;

use crate::entry::FileEntry;

/// Parsed LS_COLORS database.
#[derive(Debug, Default, Clone)]
pub struct Colors {
    pub dir: String,
    pub link: String,
    pub multi_hard_link: String,
    pub exec: String,
    pub fifo: String,
    pub socket: String,
    pub block: String,
    pub char: String,
    pub missing: String,
    pub setuid: String,
    pub setgid: String,
    pub sticky_other_writable: String,
    pub other_writable: String,
    pub sticky: String,
    pub ext: HashMap<String, String>,
}

impl Colors {
    /// Parse an LS_COLORS specification (colon-separated key=value pairs).
    pub fn parse(spec: &str) -> Colors {
        let mut c = Colors::default();
        for tok in spec.split(':') {
            if tok.is_empty() {
                continue;
            }
            let Some((key, value)) = tok.split_once('=') else {
                continue;
            };
            match key {
                "di" => c.dir = value.to_string(),
                "ln" => c.link = value.to_string(),
                "mh" => c.multi_hard_link = value.to_string(),
                "ex" => c.exec = value.to_string(),
                "pi" => c.fifo = value.to_string(),
                "so" => c.socket = value.to_string(),
                "bd" => c.block = value.to_string(),
                "cd" => c.char = value.to_string(),
                "mi" => c.missing = value.to_string(),
                "su" => c.setuid = value.to_string(),
                "sg" => c.setgid = value.to_string(),
                "tw" => c.sticky_other_writable = value.to_string(),
                "ow" => c.other_writable = value.to_string(),
                "st" => c.sticky = value.to_string(),
                "do" | "or" | "rs" | "ca" => {}
                ext if ext.starts_with("*.") => {
                    let e = ext[2..].to_lowercase();
                    if !e.is_empty() {
                        c.ext.insert(e, value.to_string());
                    }
                }
                _ => {}
            }
        }
        c
    }

    /// ANSI code for a file entry, honoring extension patterns first.
    pub fn code_for(&self, entry: &FileEntry) -> Option<String> {
        if !entry.is_dir && !entry.is_symlink && !entry.extension.is_empty() {
            if let Some(code) = self.ext.get(&entry.extension.to_lowercase()) {
                return Some(code.clone());
            }
        }

        let code = if entry.is_dir {
            &self.dir
        } else if entry.is_symlink {
            &self.link
        } else if entry.is_pipe {
            &self.fifo
        } else if entry.is_socket {
            &self.socket
        } else if entry.is_block_device {
            &self.block
        } else if entry.is_char_device {
            &self.char
        } else if entry.is_executable {
            &self.exec
        } else {
            ""
        };

        if code.is_empty() || code == "0" || code == "00" {
            None
        } else {
            Some(code.to_string())
        }
    }
}

/// Global LS_COLORS parsed once from the environment.
pub fn global() -> Option<&'static Colors> {
    static COLORS: OnceLock<Option<Colors>> = OnceLock::new();
    COLORS
        .get_or_init(|| {
            let spec = std::env::var("LS_COLORS").ok()?;
            if spec.trim().is_empty() {
                None
            } else {
                Some(Colors::parse(&spec))
            }
        })
        .as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn entry(is_dir: bool, is_symlink: bool, is_exec: bool, ext: &str) -> FileEntry {
        FileEntry {
            name: format!("x.{}", ext),
            path: PathBuf::from(format!("/tmp/x.{}", ext)),
            is_dir,
            is_symlink,
            is_executable: is_exec,
            is_hidden: false,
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
            nlink: 1,
            uid: 0,
            gid: 0,
            blocks: 0,
            inode: 0,
            dev: 0,
            symlink_target: None,
            extension: ext.to_string(),
            git_status: None,
        }
    }

    #[test]
    fn parse_ext_patterns_and_keys() {
        let c = Colors::parse("di=01;34:*.rs=01;31:*.tar.gz=31");
        assert_eq!(c.dir, "01;34");
        assert_eq!(c.ext.get("rs").map(String::as_str), Some("01;31"));
        assert_eq!(c.ext.get("tar.gz").map(String::as_str), Some("31"));
    }

    #[test]
    fn extension_wins_over_kind_for_regular_files() {
        let c = Colors::parse("di=34:ex=32:*.sh=36");
        let e = entry(false, false, true, "sh");
        assert_eq!(c.code_for(&e).as_deref(), Some("36"));
    }

    #[test]
    fn kind_codes_apply() {
        let c = Colors::parse("di=34:ln=36:ex=32:so=35");
        assert_eq!(
            c.code_for(&entry(true, false, false, "")).as_deref(),
            Some("34")
        );
        assert_eq!(
            c.code_for(&entry(false, true, false, "log")).as_deref(),
            Some("36")
        );
        assert_eq!(
            c.code_for(&entry(false, false, true, "bin")).as_deref(),
            Some("32")
        );
        // No code for plain unlisted files
        assert_eq!(c.code_for(&entry(false, false, false, "txt")), None);
    }

    #[test]
    fn zero_code_disables_color() {
        let c = Colors::parse("di=0");
        assert_eq!(c.code_for(&entry(true, false, false, "")), None);
    }
}
