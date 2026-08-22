use std::collections::HashMap;
use std::path::Path;
use std::time::SystemTime;

use chrono::{DateTime, Local};

use crate::colors;
use crate::entry::FileEntry;

// ---------------------------------------------------------------------------
// Quoting styles
// ---------------------------------------------------------------------------

/// How filenames should be quoted in output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotingStyle {
    /// Print names raw (control chars become `?`)
    Literal,
    /// Quote with single quotes only when the name contains special characters
    Shell,
    /// Always quote with single quotes
    ShellAlways,
    /// Double quotes with C-style escapes
    C,
    /// C-style escapes without surrounding quotes
    Escape,
}

/// Parse a `--quoting-style` value.
pub fn parse_quoting_style(s: &str) -> Option<QuotingStyle> {
    match s {
        "literal" => Some(QuotingStyle::Literal),
        "shell" => Some(QuotingStyle::Shell),
        "shell-always" | "shell-escape-always" | "always" => Some(QuotingStyle::ShellAlways),
        "c" | "c-maybe" => Some(QuotingStyle::C),
        "escape" | "c-escape" => Some(QuotingStyle::Escape),
        _ => None,
    }
}

fn is_shell_special(c: char) -> bool {
    matches!(
        c,
        '|' | '&'
            | ';'
            | '<'
            | '>'
            | '('
            | ')'
            | '$'
            | '`'
            | '\\'
            | '"'
            | '\''
            | ' '
            | '\t'
            | '\n'
            | '*'
            | '?'
            | '['
            | '#'
            | '~'
            | '='
            | '%'
    ) || c.is_control()
}

fn needs_quoting(name: &str) -> bool {
    name.is_empty() || name.chars().any(is_shell_special)
}

fn push_c_escaped(out: &mut String, c: char) {
    match c {
        '\u{7}' => out.push_str("\\a"),
        '\u{8}' => out.push_str("\\b"),
        '\u{c}' => out.push_str("\\f"),
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        '\u{b}' => out.push_str("\\v"),
        '\\' => out.push_str("\\\\"),
        '"' => out.push_str("\\\""),
        c if (c as u32) < 0x20 || (c as u32) == 0x7f => {
            let b = c as u32;
            if b < 0o40 {
                out.push_str(&format!("\\{:03o}", b));
            } else {
                out.push_str("\\177");
            }
        }
        c => out.push(c),
    }
}

/// Quote a filename according to the given style.
pub fn quote_name(name: &str, style: QuotingStyle) -> String {
    let mut escaped = String::with_capacity(name.len());
    match style {
        QuotingStyle::Literal => {
            for c in name.chars() {
                if c.is_control() {
                    escaped.push('?');
                } else {
                    escaped.push(c);
                }
            }
        }
        _ => {
            for c in name.chars() {
                push_c_escaped(&mut escaped, c);
            }
        }
    }

    match style {
        QuotingStyle::Literal => escaped,
        QuotingStyle::Shell => {
            if needs_quoting(name) {
                format!("'{}'", escaped.replace('\'', "'\\''"))
            } else {
                escaped
            }
        }
        QuotingStyle::ShellAlways => format!("'{}'", escaped.replace('\'', "'\\''")),
        QuotingStyle::C => format!("\"{}\"", escaped),
        QuotingStyle::Escape => escaped,
    }
}

// ---------------------------------------------------------------------------
// Time styles
// ---------------------------------------------------------------------------

/// Timestamp rendering style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimeStyle {
    Default,
    Iso,
    LongIso,
    FullIso,
    Relative,
    Custom(String),
}

/// Parse a `--time-style` value.
pub fn parse_time_style(s: &str) -> Option<TimeStyle> {
    match s {
        "default" | "locale" => Some(TimeStyle::Default),
        "iso" | "iso8601" => Some(TimeStyle::Iso),
        "long-iso" | "iso8601-long" => Some(TimeStyle::LongIso),
        "full-iso" | "iso8601-full" => Some(TimeStyle::FullIso),
        "relative" => Some(TimeStyle::Relative),
        fmt if fmt.starts_with('+') => Some(TimeStyle::Custom(fmt[1..].to_string())),
        _ => None,
    }
}

/// Format a timestamp for display using the given style.
pub fn format_time_styled(time: Option<SystemTime>, style: &TimeStyle) -> String {
    let time = match time {
        Some(t) => t,
        None => return " ".repeat(default_time_width(style)),
    };

    let datetime: DateTime<Local> = time.into();

    match style {
        TimeStyle::Default => format_time_default(datetime),
        TimeStyle::LongIso => datetime.format("%Y-%m-%d %H:%M").to_string(),
        TimeStyle::FullIso => datetime.format("%Y-%m-%d %H:%M:%S.%3f %z").to_string(),
        TimeStyle::Iso => {
            let now = Local::now();
            let six_months_ago = now - chrono::Duration::days(182);
            if datetime < six_months_ago || datetime > now + chrono::Duration::hours(1) {
                datetime.format("%Y-%m-%d").to_string()
            } else {
                datetime.format("%b %e %H:%M").to_string()
            }
        }
        TimeStyle::Relative => relative_time(datetime),
        TimeStyle::Custom(fmt) => datetime.format(fmt).to_string(),
    }
}

fn default_time_width(style: &TimeStyle) -> usize {
    match style {
        TimeStyle::Default => 12,
        TimeStyle::Iso => 11,
        TimeStyle::LongIso => 16,
        TimeStyle::FullIso => 27,
        TimeStyle::Relative => 12,
        TimeStyle::Custom(_) => 12,
    }
}

fn format_time_default(datetime: DateTime<Local>) -> String {
    let now = Local::now();
    let six_months_ago = now - chrono::Duration::days(182);

    if datetime < six_months_ago || datetime > now + chrono::Duration::hours(1) {
        datetime.format("%b %e  %Y").to_string()
    } else {
        datetime.format("%b %e %H:%M").to_string()
    }
}

fn relative_time(datetime: DateTime<Local>) -> String {
    let now = Local::now();
    let diff = now.signed_duration_since(datetime);
    let secs = diff.num_seconds().abs();

    let label = if secs < 45 {
        return "now".to_string();
    } else if secs < 90 {
        "1 minute".to_string()
    } else if secs < 45 * 60 {
        format!("{} minutes", secs / 60)
    } else if secs < 90 * 60 {
        "1 hour".to_string()
    } else if secs < 22 * 3600 {
        format!("{} hours", secs / 3600)
    } else if secs < 36 * 3600 {
        "1 day".to_string()
    } else if secs < 25 * 86400 {
        format!("{} days", secs / 86400)
    } else if secs < 45 * 86400 {
        "1 week".to_string()
    } else if secs < 320 * 86400 {
        format!("{} weeks", secs / (7 * 86400))
    } else if secs < 548 * 86400 {
        "1 year".to_string()
    } else {
        format!("{} years", secs / (365 * 86400))
    };

    if diff.num_seconds() >= 0 {
        format!("{} ago", label)
    } else {
        format!("in {}", label)
    }
}

// ---------------------------------------------------------------------------
// Sizes, permissions, timestamps
// ---------------------------------------------------------------------------
// Block sizes
// ---------------------------------------------------------------------------

/// Parse a block-size spec like `4K`, `1M`, `10MB`, `K`, `1024`.
pub fn parse_block_size(s: &str) -> Option<u64> {
    let s = s.trim();
    let digits_end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let (num_part, suffix) = s.split_at(digits_end);

    let multiplier: u64 = match suffix {
        "" | "B" | "b" => 1,
        "KB" | "kB" | "kb" => 1000,
        "KiB" | "kib" => 1024,
        "K" | "k" => 1024,
        "MB" | "mB" | "mb" => 1000 * 1000,
        "MiB" | "mib" => 1024 * 1024,
        "M" | "m" => 1024 * 1024,
        "GB" | "gB" | "gb" => 1000 * 1000 * 1000,
        "GiB" | "gib" => 1024 * 1024 * 1024,
        "G" | "g" => 1024 * 1024 * 1024,
        "TB" => 1000_u64.pow(4),
        "TiB" => 1024_u64.pow(4),
        "T" | "t" => 1024_u64.pow(4),
        "PB" => 1000_u64.pow(5),
        "PiB" => 1024_u64.pow(5),
        _ => return None,
    };

    let n: u64 = if num_part.is_empty() {
        1
    } else {
        num_part.parse().ok()?
    };
    if n == 0 {
        return None;
    }
    n.checked_mul(multiplier)
}

/// Divide rounding up; used for --block-size scaling.
pub fn scale_up(bytes: u64, block_size: u64) -> u64 {
    bytes.div_ceil(block_size)
}

// ---------------------------------------------------------------------------
// Sizes, permissions, timestamps
// ---------------------------------------------------------------------------

/// Format a file size for display.
pub fn format_size(size: u64, human: bool, si: bool) -> String {
    if !human {
        return size.to_string();
    }

    let base: f64 = if si { 1000.0 } else { 1024.0 };
    let units = if si {
        &["B", "kB", "MB", "GB", "TB", "PB"][..]
    } else {
        &["", "K", "M", "G", "T", "P"][..]
    };

    if size == 0 {
        return if si {
            "0B".to_string()
        } else {
            "0".to_string()
        };
    }

    let mut val = size as f64;
    let mut unit_idx = 0;

    while val >= base && unit_idx < units.len() - 1 {
        val /= base;
        unit_idx += 1;
    }

    if unit_idx == 0 {
        format!("{}{}", size, units[0])
    } else if val < 10.0 {
        format!("{:.1}{}", val, units[unit_idx])
    } else {
        format!("{:.0}{}", val, units[unit_idx])
    }
}

/// Size string honoring human/si/block-size settings.
pub fn display_size(bytes: u64, human: bool, si: bool, block_size: Option<u64>) -> String {
    match block_size {
        Some(bs) if !human && !si => scale_up(bytes, bs).to_string(),
        _ => format_size(bytes, human, si),
    }
}

/// Format the permission mode as an `ls -l` style string (e.g., drwxr-xr-x).
pub fn format_permissions(mode: u32, is_dir: bool, is_symlink: bool) -> String {
    let mut s = String::with_capacity(10);

    // File type character
    if is_symlink {
        s.push('l');
    } else if is_dir {
        s.push('d');
    } else if mode & 0o170000 == 0o010000 {
        s.push('p'); // FIFO
    } else if mode & 0o170000 == 0o020000 {
        s.push('c'); // char device
    } else if mode & 0o170000 == 0o060000 {
        s.push('b'); // block device
    } else if mode & 0o170000 == 0o140000 {
        s.push('s'); // socket
    } else {
        s.push('-');
    }

    // Owner
    s.push(if mode & 0o400 != 0 { 'r' } else { '-' });
    s.push(if mode & 0o200 != 0 { 'w' } else { '-' });
    s.push(if mode & 0o4000 != 0 {
        if mode & 0o100 != 0 {
            's'
        } else {
            'S'
        }
    } else if mode & 0o100 != 0 {
        'x'
    } else {
        '-'
    });

    // Group
    s.push(if mode & 0o040 != 0 { 'r' } else { '-' });
    s.push(if mode & 0o020 != 0 { 'w' } else { '-' });
    s.push(if mode & 0o2000 != 0 {
        if mode & 0o010 != 0 {
            's'
        } else {
            'S'
        }
    } else if mode & 0o010 != 0 {
        'x'
    } else {
        '-'
    });

    // Others
    s.push(if mode & 0o004 != 0 { 'r' } else { '-' });
    s.push(if mode & 0o002 != 0 { 'w' } else { '-' });
    s.push(if mode & 0o1000 != 0 {
        if mode & 0o001 != 0 {
            't'
        } else {
            'T'
        }
    } else if mode & 0o001 != 0 {
        'x'
    } else {
        '-'
    });

    s
}

// ---------------------------------------------------------------------------
// Hyperlinks (OSC 8)
// ---------------------------------------------------------------------------

fn percent_encode_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    let mut out = String::with_capacity(s.len() + 8);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn hostname() -> String {
    #[cfg(target_os = "linux")]
    unsafe {
        let mut buf = [0u8; 256];
        if libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) == 0 {
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            return String::from_utf8_lossy(&buf[..end]).into_owned();
        }
    }
    String::new()
}

/// Wrap a rendered filename in an OSC 8 hyperlink when enabled.
pub fn hyperlink_wrap(path: &Path, rendered: &str, enabled: bool) -> String {
    if !enabled {
        return rendered.to_string();
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let host = hostname();
    let url = format!("file://{}{}", host, percent_encode_path(&abs));
    format!("\x1b]8;;{}\x1b\\{}\x1b]8;;\x1b\\", url, rendered)
}

// ---------------------------------------------------------------------------
// Long-format entry rendering
// ---------------------------------------------------------------------------

/// Column width hints shared by header and row renderers.
#[derive(Debug, Clone, Copy, Default)]
pub struct LongWidths {
    pub inode: usize,
    pub blocks: usize,
    pub nlink: usize,
    pub owner: usize,
    pub group: usize,
    pub size: usize,
    pub time: usize,
}

/// SELinux context for a path (Linux only; empty string elsewhere).
pub fn selinux_context(path: &Path) -> String {
    crate::selinux::getfilecon(path)
}

/// Options affecting long-format rendering, derived once from CLI args.
#[derive(Debug, Clone)]
pub struct LongOpts {
    pub show_icons: bool,
    pub show_owner: bool,
    pub show_group: bool,
    pub show_inode: bool,
    pub show_blocks: bool,
    pub show_author: bool,
    pub show_context: bool,
    pub context_width: usize,
    pub human_readable: bool,
    pub si: bool,
    pub numeric_ids: bool,
    pub block_size: Option<u64>,
    pub total_size: bool,
    pub use_color: bool,
    pub time_kind: crate::entry::TimeKind,
    pub time_style: TimeStyle,
}

/// Render the metadata columns of a long listing line (everything before the name).
#[allow(clippy::too_many_arguments)]
pub fn long_meta_prefix(
    entry: &FileEntry,
    icon_str: &str,
    opts: &LongOpts,
    user_cache: &mut HashMap<u32, String>,
    group_cache: &mut HashMap<u32, String>,
    w: &LongWidths,
) -> String {
    let mut line = String::with_capacity(96);

    if opts.show_inode {
        line.push_str(&format!("{:>width$} ", entry.inode, width = w.inode));
    }

    if opts.show_blocks {
        let blocks = allocated_units(entry.blocks, opts.block_size);
        line.push_str(&format!("{:>width$} ", blocks, width = w.blocks));
    }

    if opts.show_icons {
        line.push_str(icon_str);
        line.push(' ');
    }

    let perms = format_permissions(entry.mode, entry.is_dir, entry.is_symlink);
    if opts.use_color {
        line.push_str(&colorize_permissions(&perms));
    } else {
        line.push_str(&perms);
    }

    line.push_str(&format!(" {:>width$}", entry.nlink, width = w.nlink));

    if opts.show_context {
        let ctx = selinux_context(&entry.path);
        line.push_str(&format!(" {:<width$}", ctx, width = opts.context_width));
    }

    if opts.show_owner {
        let owner = if opts.numeric_ids {
            entry.uid.to_string()
        } else {
            crate::entry::get_username(entry.uid, user_cache)
        };
        line.push_str(&format!(" {:<width$}", owner, width = w.owner));
    }

    if opts.show_group {
        let group = if opts.numeric_ids {
            entry.gid.to_string()
        } else {
            crate::entry::get_groupname(entry.gid, group_cache)
        };
        line.push_str(&format!(" {:<width$}", group, width = w.group));
    }

    if opts.show_author {
        let author = if opts.numeric_ids {
            entry.uid.to_string()
        } else {
            crate::entry::get_username(entry.uid, user_cache)
        };
        line.push_str(&format!(" {:<width$}", author, width = w.owner));
    }

    let size_bytes = effective_size(entry, opts.total_size);
    let size_str = display_size(size_bytes, opts.human_readable, opts.si, opts.block_size);
    line.push_str(&format!(" {:>width$}", size_str, width = w.size));

    line.push(' ');
    let s = format_time_styled(entry.time_of(opts.time_kind), &opts.time_style);
    line.push_str(&format!("{:<width$}", s, width = w.time.max(s.len())));
    line.push(' ');

    line
}

/// Effective byte count shown in the size column (aggregated for dirs on request).
pub fn effective_size(entry: &FileEntry, total_size: bool) -> u64 {
    if total_size && entry.is_dir {
        crate::entry::dir_size(&entry.path)
    } else {
        entry.size
    }
}

/// Allocated-block count in requested units (defaults to 1K blocks).
pub fn allocated_units(blocks512: u64, block_size: Option<u64>) -> u64 {
    let bytes = blocks512 * 512;
    match block_size {
        Some(bs) => scale_up(bytes, bs),
        None => bytes / 1024,
    }
}

/// Format a complete long-listing line including the name.
#[allow(clippy::too_many_arguments)]
pub fn format_long_entry(
    entry: &FileEntry,
    icon_str: &str,
    opts: &LongOpts,
    quoted_name: &str,
    hyperlink: bool,
    user_cache: &mut HashMap<u32, String>,
    group_cache: &mut HashMap<u32, String>,
    w: &LongWidths,
) -> String {
    let mut line = long_meta_prefix(entry, icon_str, opts, user_cache, group_cache, w);

    let colored = colorize_filename_named(entry, quoted_name, opts.use_color);
    let linked = hyperlink_wrap(&entry.path, &colored, hyperlink);
    line.push_str(&linked);

    if entry.is_symlink {
        if let Some(ref target) = entry.symlink_target {
            line.push_str(" -> ");
            if opts.use_color {
                line.push_str(&format!("\x1b[36m{}\x1b[0m", target));
            } else {
                line.push_str(target);
            }
        }
    }

    line
}

/// Colorize an arbitrary (possibly quoted/escaped) display name by file type.
pub fn colorize_filename_named(entry: &FileEntry, display_name: &str, use_color: bool) -> String {
    if !use_color {
        return display_name.to_string();
    }

    // LS_COLORS overrides when available
    if let Some(code) = colors::global().and_then(|c| c.code_for(entry)) {
        return wrap_ansi(display_name, &code);
    }

    if entry.is_dir {
        format!("\x1b[1;34m{}\x1b[0m", display_name)
    } else if entry.is_symlink {
        format!("\x1b[36m{}\x1b[0m", display_name)
    } else if entry.is_executable {
        format!("\x1b[1;32m{}\x1b[0m", display_name)
    } else if entry.is_pipe {
        format!("\x1b[33m{}\x1b[0m", display_name)
    } else if entry.is_socket {
        format!("\x1b[1;35m{}\x1b[0m", display_name)
    } else if entry.is_block_device || entry.is_char_device {
        format!("\x1b[1;33m{}\x1b[0m", display_name)
    } else {
        let ext = entry.extension.to_lowercase();
        match ext.as_str() {
            "zip" | "tar" | "gz" | "bz2" | "xz" | "7z" | "rar" | "tgz" | "tbz2" | "txz" | "zst"
            | "deb" | "rpm" | "iso" | "dmg" => format!("\x1b[1;31m{}\x1b[0m", display_name),
            "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "bmp" | "ico" | "tiff" | "tif"
            | "psd" | "heic" | "avif" => format!("\x1b[35m{}\x1b[0m", display_name),
            "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "wma" | "opus" => {
                format!("\x1b[36m{}\x1b[0m", display_name)
            }
            "mp4" | "mov" | "avi" | "mkv" | "webm" | "flv" | "wmv" | "m4v" | "mpg" | "mpeg" => {
                format!("\x1b[1;35m{}\x1b[0m", display_name)
            }
            _ => display_name.to_string(),
        }
    }
}

fn wrap_ansi(text: &str, code: &str) -> String {
    if code.is_empty() || code == "0" || code == "00" {
        return text.to_string();
    }
    format!("\x1b[{}m{}\x1b[0m", code, text)
}

/// Colorize permission string.
fn colorize_permissions(perms: &str) -> String {
    let mut result = String::with_capacity(perms.len() * 5);
    for c in perms.chars() {
        match c {
            'd' => result.push_str(&format!("\x1b[1;34m{}\x1b[0m", c)),
            'l' => result.push_str(&format!("\x1b[1;36m{}\x1b[0m", c)),
            'r' => result.push_str(&format!("\x1b[33m{}\x1b[0m", c)),
            'w' => result.push_str(&format!("\x1b[31m{}\x1b[0m", c)),
            'x' | 's' | 't' => result.push_str(&format!("\x1b[1;32m{}\x1b[0m", c)),
            'S' | 'T' => result.push_str(&format!("\x1b[32m{}\x1b[0m", c)),
            '-' => result.push_str(&format!("\x1b[90m{}\x1b[0m", c)),
            _ => result.push(c),
        }
    }
    result
}

/// Get the classify indicator for a file.
pub fn classify_indicator(entry: &FileEntry, full: bool) -> &'static str {
    if entry.is_dir {
        "/"
    } else if entry.is_symlink {
        "@"
    } else if entry.is_pipe {
        "|"
    } else if entry.is_socket {
        "="
    } else if full && entry.is_executable {
        "*"
    } else {
        ""
    }
}

/// Calculate the total blocks for a list of entries (for long-format "total" line).
pub fn total_blocks(entries: &[FileEntry]) -> u64 {
    entries.iter().map(|e| e.blocks).sum::<u64>() / 2 // 512-byte -> 1K blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_literal_passes_through() {
        assert_eq!(quote_name("a b.txt", QuotingStyle::Literal), "a b.txt");
        assert_eq!(quote_name("tab\there", QuotingStyle::Literal), "tab?here");
        assert_eq!(quote_name("nl\nx", QuotingStyle::Literal), "nl?x");
    }

    #[test]
    fn quoting_shell_quotes_only_when_needed() {
        assert_eq!(quote_name("plain.txt", QuotingStyle::Shell), "plain.txt");
        assert_eq!(quote_name("has space", QuotingStyle::Shell), "'has space'");
        assert_eq!(quote_name("it's", QuotingStyle::Shell), "'it'\\''s'");
        assert_eq!(quote_name("always", QuotingStyle::ShellAlways), "'always'");
    }

    #[test]
    fn quoting_c_and_escape() {
        assert_eq!(quote_name("a\nb", QuotingStyle::C), "\"a\\nb\"");
        assert_eq!(quote_name("a\tb", QuotingStyle::Escape), "a\\tb");
        assert_eq!(quote_name("q\"uote", QuotingStyle::C), "\"q\\\"uote\"");
        assert_eq!(quote_name("\u{1}", QuotingStyle::C), "\"\\001\"");
        assert_eq!(quote_name("\u{7f}", QuotingStyle::Escape), "\\177");
    }

    #[test]
    fn quoting_style_parsing() {
        assert_eq!(
            parse_quoting_style("shell-always"),
            Some(QuotingStyle::ShellAlways)
        );
        assert_eq!(parse_quoting_style("c"), Some(QuotingStyle::C));
        assert_eq!(parse_quoting_style("bogus"), None);
    }

    #[test]
    fn block_size_parsing() {
        assert_eq!(parse_block_size("1024"), Some(1024));
        assert_eq!(parse_block_size("K"), Some(1024));
        assert_eq!(parse_block_size("4K"), Some(4 * 1024));
        assert_eq!(parse_block_size("KB"), Some(1000));
        assert_eq!(parse_block_size("2MB"), Some(2_000_000));
        assert_eq!(parse_block_size("1MiB"), Some(1024 * 1024));
        assert_eq!(parse_block_size(""), Some(1));
        assert_eq!(parse_block_size("0K"), None);
        assert_eq!(parse_block_size("X"), None);
    }

    #[test]
    fn scale_up_rounds_toward_infinity() {
        assert_eq!(scale_up(4097, 4096), 2);
        assert_eq!(scale_up(4096, 4096), 1);
        assert_eq!(scale_up(0, 4096), 0);
    }

    #[test]
    fn human_sizes() {
        assert_eq!(format_size(512, false, false), "512");
        assert_eq!(format_size(1023, true, false), "1023");
        assert_eq!(format_size(1024, true, false), "1.0K");
        assert_eq!(format_size(15360, true, false), "15K");
        assert_eq!(format_size(1500000, true, true), "1.5MB");
        assert_eq!(format_size(0, true, true), "0B");
    }

    #[test]
    fn display_size_with_block_size() {
        assert_eq!(display_size(4097, false, false, Some(1024)), "5");
        assert_eq!(display_size(4097, true, false, Some(1024)), "4.0K");
    }

    #[test]
    fn allocated_units_default_is_kib() {
        assert_eq!(allocated_units(4, None), 2);
        assert_eq!(allocated_units(4, Some(4096)), 1);
    }

    #[test]
    fn permission_bits_render() {
        assert_eq!(format_permissions(0o755, true, false), "drwxr-xr-x");
        assert_eq!(format_permissions(0o644, false, false), "-rw-r--r--");
        assert_eq!(
            format_permissions(0o777 | 0o120000, false, true),
            "lrwxrwxrwx"
        );
        assert_eq!(format_permissions(0o4755, false, false), "-rwsr-xr-x");
        assert_eq!(format_permissions(0o2755, false, false), "-rwxr-sr-x");
        assert_eq!(format_permissions(0o1777, true, false), "drwxrwxrwt");
        assert_eq!(format_permissions(0o1776, true, false), "drwxrwxrwT");
    }

    #[test]
    fn time_style_parsing() {
        assert_eq!(parse_time_style("long-iso"), Some(TimeStyle::LongIso));
        assert_eq!(parse_time_style("full-iso"), Some(TimeStyle::FullIso));
        assert_eq!(
            parse_time_style("+%Y_%m"),
            Some(TimeStyle::Custom("%Y_%m".into()))
        );
        assert_eq!(parse_time_style("nope"), None);
    }

    #[test]
    fn long_iso_rendering() {
        use std::time::{Duration, UNIX_EPOCH};
        let t = UNIX_EPOCH + Duration::from_secs(1000000000);
        assert_eq!(
            format_time_styled(Some(t), &TimeStyle::LongIso).len(),
            "2001-01-01 00:00".len()
        );
        assert_eq!(
            format_time_styled(None, &TimeStyle::LongIso),
            " ".repeat(16)
        );
    }

    #[test]
    fn custom_format_rendering() {
        use std::time::{Duration, UNIX_EPOCH};
        let t = UNIX_EPOCH + Duration::from_secs(1577836800); // 2020-01-01 UTC
        let s = format_time_styled(Some(t), &TimeStyle::Custom("%Y".into()));
        assert!(s.starts_with('2'), "got {}", s);
    }

    #[test]
    fn relative_buckets() {
        let now = chrono::Local::now();
        let min = chrono::Duration::minutes;
        assert_eq!(relative_time(now), "now");
        assert_eq!(relative_time(now - min(30)), "30 minutes ago");
        assert_eq!(relative_time(now + min(90)), "in 1 hour");
        assert_eq!(relative_time(now - min(72 * 60)), "3 days ago");
    }
}
