use unicode_width::UnicodeWidthStr;

/// Calculate the display width of a string, ignoring ANSI escape sequences.
pub fn display_width(s: &str) -> usize {
    let stripped = strip_ansi(s);
    UnicodeWidthStr::width(stripped.as_str())
}

/// Strip ANSI escape sequences from a string (CSI and OSC, including OSC 8 links).
pub fn strip_ansi(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();

    while let Some(c) = chars.next() {
        if c != '\x1b' {
            if c != '\u{7}' {
                result.push(c);
            }
            continue;
        }
        match chars.peek() {
            Some('[') => {
                chars.next();
                // Consume parameters up to the final byte in @..~ range
                while let Some(&n) = chars.peek() {
                    chars.next();
                    if ('@'..='~').contains(&n) {
                        break;
                    }
                }
            }
            Some(']') => {
                chars.next();
                // OSC sequence: terminated by BEL or ESC \
                loop {
                    match chars.peek().copied() {
                        None => break,
                        Some('\u{7}') => {
                            chars.next();
                            break;
                        }
                        Some('\x1b') => {
                            chars.next();
                            if chars.peek() == Some(&'\\') {
                                chars.next();
                            }
                            break;
                        }
                        Some(_) => {
                            chars.next();
                        }
                    }
                }
            }
            _ => {}
        }
    }

    result
}

/// Format entries into a multi-column grid.
/// `items` - pre-formatted strings (with ANSI colors).
/// `term_width` - terminal width in columns.
/// `tabsize` - tab stop width.
/// `by_rows` - if true, fill rows first (like `ls -x`); if false, fill columns first.
pub fn format_grid(items: &[String], term_width: usize, tabsize: usize, by_rows: bool) -> String {
    if items.is_empty() {
        return String::new();
    }

    let tabsize = if tabsize == 0 { 8 } else { tabsize };

    // Find the maximum display width
    let max_len = items.iter().map(|s| display_width(s)).max().unwrap_or(0);

    // A single name wider than the terminal: fall back to one per line
    if max_len >= term_width {
        let mut out = String::with_capacity(items.iter().map(|s| s.len() + 1).sum());
        for item in items {
            out.push_str(item);
            out.push('\n');
        }
        return out;
    }

    // Calculate column width (align to tab stops)
    let col_width = if max_len == 0 {
        tabsize
    } else {
        let w = max_len.div_ceil(tabsize) * tabsize;
        if w <= max_len {
            max_len + tabsize
        } else {
            w
        }
    };

    let cols = (term_width / col_width).max(1);
    let rows = items.len().div_ceil(cols);

    let mut output = String::with_capacity(items.len() * (col_width + 2));

    for i in 0..rows {
        for j in 0..cols {
            let index = if by_rows { i * cols + j } else { i + j * rows };

            if index >= items.len() {
                continue;
            }

            let item = &items[index];
            let d_len = display_width(item);

            // Determine if there's a next item in this row
            let has_next = if by_rows {
                j != cols - 1 && (index + 1) < items.len()
            } else {
                j != cols - 1 && (index + rows) < items.len()
            };

            output.push_str(item);

            if has_next {
                let offset = d_len % col_width;
                let padding = if offset == 0 {
                    tabsize
                } else {
                    let p = col_width - offset;
                    if p < 1 {
                        tabsize
                    } else {
                        p
                    }
                };
                for _ in 0..padding {
                    output.push(' ');
                }
            }
        }
        output.push('\n');
    }

    output
}

/// Format entries as one-per-line.
pub fn format_single_column(items: &[String], terminator: char) -> String {
    let mut output = String::with_capacity(items.len() * 40);
    for item in items {
        output.push_str(item);
        output.push(terminator);
    }
    output
}

/// Format entries as comma-separated.
pub fn format_comma(items: &[String], term_width: usize) -> String {
    if items.is_empty() {
        return String::new();
    }

    let mut output = String::with_capacity(items.len() * 20);
    let mut line_len: usize = 0;

    for (i, item) in items.iter().enumerate() {
        let d_len = display_width(item);
        let separator = if i < items.len() - 1 { ", " } else { "" };
        let needed = d_len + separator.len();

        if line_len > 0 && line_len + needed > term_width {
            output.push('\n');
            line_len = 0;
        }

        output.push_str(item);
        output.push_str(separator);
        line_len += needed;
    }

    if !output.ends_with('\n') {
        output.push('\n');
    }

    output
}

/// Get terminal width, with optional override.
pub fn get_terminal_width(override_width: Option<usize>) -> usize {
    if let Some(w) = override_width {
        return w;
    }
    terminal_size::terminal_size()
        .map(|(w, _)| w.0 as usize)
        .unwrap_or(80)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_csi_sequences() {
        assert_eq!(strip_ansi("\x1b[1;34mhi\x1b[0m"), "hi");
        assert_eq!(strip_ansi("plain"), "plain");
        assert_eq!(strip_ansi("a\x1b[2Kb"), "ab");
    }

    #[test]
    fn strip_osc8_hyperlinks() {
        let link = "\x1b]8;;file://host/a b\x1b\\name\x1b]8;;\x1b\\";
        assert_eq!(strip_ansi(link), "name");
        let bel = "\x1b]8;;file:///x\u{7}n\u{7}";
        assert_eq!(strip_ansi(bel), "n");
    }

    #[test]
    fn display_width_ignores_codes_and_counts_wide_chars() {
        assert_eq!(display_width("\x1b[31mabc\x1b[0m"), 3);
        assert_eq!(display_width("\x1b]8;;url\x1b\\ab\x1b]8;;\x1b\\"), 2);
        assert_eq!(display_width("日本語"), 6);
        assert_eq!(display_width(""), 0);
    }

    #[test]
    fn grid_falls_back_when_name_exceeds_width() {
        let items = vec![
            "short".to_string(),
            "a-very-long-name-beyond-width".to_string(),
        ];
        let out = format_grid(&items, 10, 8, false);
        assert_eq!(out.lines().count(), 2);
        assert_eq!(strip_ansi(&out), "short\na-very-long-name-beyond-width\n");
    }

    #[test]
    fn comma_mode_wraps_lines() {
        let items: Vec<String> = (0..5).map(|i| i.to_string()).collect();
        let out = format_comma(&items, 4);
        let stripped = strip_ansi(&out);
        assert!(stripped.contains(", "));
        assert!(stripped.ends_with('\n'));
        // Each line must fit the width
        for line in stripped.lines() {
            assert!(line.len() <= 4, "line too long: {}", line);
        }
    }
}
