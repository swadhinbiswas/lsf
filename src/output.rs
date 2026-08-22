use std::collections::HashMap;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use crate::cli::Args;
use crate::entry::{self, FileEntry, VisitedSet};
use crate::format::{self, LongOpts, LongWidths, QuotingStyle};
use crate::git::{self, GitRepo};
use crate::grid;
use crate::icons::{self, IconEntry};

/// Shared rendering context derived once from CLI args.
pub struct Ctx {
    pub args: Args,
    pub icon_map: HashMap<&'static str, IconEntry>,
    pub use_color: bool,
    pub show_icons: bool,
    pub term_width: usize,
    pub terminator: char,
    pub quoting: QuotingStyle,
    pub hyperlink: bool,
    pub block_size: Option<u64>,
}

impl Ctx {
    fn new(args: &Args) -> Self {
        let icon_map = if args.no_icons {
            HashMap::new()
        } else {
            icons::build_icon_map()
        };
        Ctx {
            args: args.clone(),
            icon_map,
            use_color: args.use_color(),
            show_icons: !args.no_icons,
            term_width: grid::get_terminal_width(args.term_width),
            terminator: if args.zero { '\0' } else { '\n' },
            quoting: args.quoting(),
            hyperlink: args.hyperlink_enabled(),
            block_size: args.block_size_bytes(),
        }
    }

    fn long_opts(&self) -> LongOpts {
        LongOpts {
            show_icons: self.show_icons,
            show_owner: !self.args.long_no_owner,
            show_group: !self.args.long_no_group && !self.args.no_group,
            show_inode: self.args.inode,
            show_blocks: self.args.show_size,
            show_author: self.args.author,
            show_context: self.args.context,
            context_width: 0,
            human_readable: self.args.human_readable,
            si: self.args.si,
            numeric_ids: self.args.numeric_uid_gid,
            block_size: self.block_size,
            total_size: self.args.total_size,
            use_color: self.use_color,
            time_kind: self.args.time_kind(),
            time_style: self.args.time_style_resolved(),
        }
    }
}

/// Main output driver. Takes parsed args and runs the listing.
pub fn run(args: &Args) -> io::Result<()> {
    let ctx = Ctx::new(args);
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());

    let paths: Vec<&str> = args.paths.iter().map(|s| s.as_str()).collect();
    let multi = paths.len() > 1;

    // Separate files and directories
    let mut file_entries: Vec<FileEntry> = Vec::new();
    let mut dir_paths: Vec<&str> = Vec::new();

    for path_str in &paths {
        let path = Path::new(path_str);
        if !path.exists() && !path.is_symlink() {
            eprintln!(
                "lsf: cannot access '{}': No such file or directory",
                path_str
            );
            continue;
        }

        if path.is_file() || path.is_symlink() && !path.is_dir() || args.directory {
            let follow = args.dereference || args.dereference_command_line;
            if let Ok(fe) = FileEntry::from_path(path, follow) {
                file_entries.push(fe);
            }
        } else {
            dir_paths.push(path_str);
        }
    }

    // Print file arguments first
    if !file_entries.is_empty() {
        if args.git {
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            if let Some(git_repo) = git::load_git_status(&cwd) {
                entry::apply_git_status(&mut file_entries, &git_repo);
            }
        }

        entry::sort_entries(&mut file_entries, args);
        print_entries(&ctx, &mut out, &file_entries)?;
        if !dir_paths.is_empty() {
            writeln!(out)?;
        }
    }

    // Print directories
    let show_header = multi || !file_entries.is_empty() || args.recursive;

    for (idx, path_str) in dir_paths.iter().enumerate() {
        let path = Path::new(path_str);

        if show_header {
            if idx > 0 || !file_entries.is_empty() {
                writeln!(out)?;
            }
            if ctx.use_color {
                writeln!(out, "\x1b[1;34m{}:\x1b[0m", path_str)?;
            } else {
                writeln!(out, "{}:", path_str)?;
            }
        }

        let git_repo = if args.git {
            git::load_git_status(path)
        } else {
            None
        };

        match entry::read_directory(path, args) {
            Ok(mut entries) => {
                if let Some(ref repo) = git_repo {
                    entry::apply_git_status(&mut entries, repo);
                }

                entry::sort_entries(&mut entries, args);

                if args.is_long() {
                    let total = format::total_blocks(&entries);
                    writeln!(out, "total {}", total)?;
                    if let Some(ref repo) = git_repo {
                        write_git_summary(&ctx, &mut out, repo)?;
                    }
                }

                print_entries(&ctx, &mut out, &entries)?;

                if args.recursive {
                    let mut visited: VisitedSet = VisitedSet::new();
                    mark_dir(&mut visited, path);

                    let mut subdirs: Vec<FileEntry> = entries
                        .iter()
                        .filter(|e| e.is_dir && e.name != "." && e.name != "..")
                        .cloned()
                        .collect();
                    subdirs.sort_by_key(|a| a.name.to_lowercase());

                    if args.reverse {
                        subdirs.reverse();
                    }

                    for subdir in subdirs {
                        if seen_dir(&visited, &subdir.path) {
                            continue;
                        }
                        let subpath = subdir.path.to_string_lossy().to_string();

                        if depth_exceeds(&subdir.path, path_str, args.max_depth) {
                            continue;
                        }

                        print_recursive(
                            &ctx,
                            &mut out,
                            &subpath,
                            &mut visited,
                            path_str,
                            git_repo.as_ref(),
                        )?;
                    }
                }
            }
            Err(e) => {
                eprintln!("lsf: cannot open directory '{}': {}", path_str, e);
            }
        }
    }

    out.flush()?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn print_recursive(
    ctx: &Ctx,
    out: &mut impl Write,
    dir_path: &str,
    visited: &mut VisitedSet,
    base_path: &str,
    git_repo: Option<&GitRepo>,
) -> io::Result<()> {
    let path = Path::new(dir_path);

    mark_dir(visited, path);

    writeln!(out)?;
    if ctx.use_color {
        writeln!(out, "\x1b[1;34m{}:\x1b[0m", dir_path)?;
    } else {
        writeln!(out, "{}:", dir_path)?;
    }

    match entry::read_directory(path, &ctx.args) {
        Ok(mut entries) => {
            if let Some(repo) = git_repo {
                entry::apply_git_status(&mut entries, repo);
            }

            entry::sort_entries(&mut entries, &ctx.args);

            if ctx.args.is_long() {
                let total = format::total_blocks(&entries);
                writeln!(out, "total {}", total)?;
                if let Some(repo) = git_repo {
                    write_git_summary(ctx, out, repo)?;
                }
            }

            print_entries(ctx, out, &entries)?;

            let mut subdirs: Vec<FileEntry> = entries
                .iter()
                .filter(|e| e.is_dir && e.name != "." && e.name != "..")
                .cloned()
                .collect();
            subdirs.sort_by_key(|a| a.name.to_lowercase());

            if ctx.args.reverse {
                subdirs.reverse();
            }

            for subdir in subdirs {
                if seen_dir(visited, &subdir.path) {
                    continue;
                }
                let subpath = subdir.path.to_string_lossy().to_string();

                if depth_exceeds(&subdir.path, base_path, ctx.args.max_depth) {
                    continue;
                }

                print_recursive(ctx, out, &subpath, visited, base_path, git_repo)?;
            }
        }
        Err(e) => {
            eprintln!("lsf: cannot open directory '{}': {}", dir_path, e);
        }
    }

    Ok(())
}

fn mark_dir(visited: &mut VisitedSet, path: &Path) {
    use std::os::unix::fs::MetadataExt;
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        visited.insert((meta.dev(), meta.ino()));
    }
}

fn seen_dir(visited: &VisitedSet, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match std::fs::symlink_metadata(path) {
        Ok(meta) => visited.contains(&(meta.dev(), meta.ino())),
        Err(_) => false,
    }
}

fn depth_exceeds(subpath: &Path, base: &str, max_depth: Option<usize>) -> bool {
    match max_depth {
        Some(max_depth) => {
            let basep = Path::new(base);
            subpath
                .strip_prefix(basep)
                .map(|p| p.components().count())
                .unwrap_or(0)
                > max_depth
        }
        None => false,
    }
}

/// Print entries for a single directory (not recursive, just the entries).
fn print_entries(ctx: &Ctx, out: &mut impl Write, entries: &[FileEntry]) -> io::Result<()> {
    if entries.is_empty() {
        return Ok(());
    }

    if ctx.args.is_long() {
        print_long(ctx, out, entries)?;
    } else if ctx.args.one_per_line {
        let items = format_items(ctx, entries);
        let output = grid::format_single_column(&items, ctx.terminator);
        write!(out, "{}", output)?;
    } else if ctx.args.comma {
        let items = format_items(ctx, entries);
        let output = grid::format_comma(&items, ctx.term_width);
        write!(out, "{}", output)?;
    } else {
        let items = format_items(ctx, entries);
        if ctx.args.zero {
            let output = grid::format_single_column(&items, '\0');
            write!(out, "{}", output)?;
        } else {
            let output =
                grid::format_grid(&items, ctx.term_width, ctx.args.tabsize, ctx.args.across);
            write!(out, "{}", output)?;
        }
    }

    Ok(())
}

/// Format items for grid / one-per-line / comma views.
fn format_items(ctx: &Ctx, entries: &[FileEntry]) -> Vec<String> {
    let show_git = ctx.args.git;

    entries
        .iter()
        .map(|entry| {
            let mut item = String::with_capacity(64);

            if ctx.args.inode {
                item.push_str(&format!("{} ", entry.inode));
            }

            if ctx.args.show_size {
                let blocks = format::allocated_units(entry.blocks, ctx.block_size);
                item.push_str(&format!("{} ", blocks));
            }

            if show_git {
                if let Some(ref status) = entry.git_status {
                    let marker = status.marker(ctx.use_color);
                    if !marker.is_empty() {
                        item.push_str(marker);
                        item.push(' ');
                    }
                }
            }

            if ctx.show_icons {
                item.push_str(&icon_for(ctx, entry));
                item.push(' ');
            }

            let quoted = format::quote_name(&entry.name, ctx.quoting);
            let colored = format::colorize_filename_named(entry, &quoted, ctx.use_color);
            item.push_str(&format::hyperlink_wrap(
                &entry.path,
                &colored,
                ctx.hyperlink,
            ));

            if ctx.args.classify {
                item.push_str(format::classify_indicator(entry, true));
            } else if ctx.args.slash_dirs && entry.is_dir {
                item.push('/');
            }

            if entry.is_symlink && ctx.args.one_per_line {
                if let Some(ref target) = entry.symlink_target {
                    item.push_str(" -> ");
                    let quoted_target = format::quote_name(target, ctx.quoting);
                    if ctx.use_color {
                        item.push_str(&format!("\x1b[36m{}\x1b[0m", quoted_target));
                    } else {
                        item.push_str(&quoted_target);
                    }
                }
            }

            item
        })
        .collect()
}

fn icon_for(ctx: &Ctx, entry: &FileEntry) -> String {
    let icon = icons::get_icon(
        &ctx.icon_map,
        &entry.name,
        entry.is_dir,
        entry.is_hidden,
        entry.is_symlink,
        entry.is_executable,
        entry.is_pipe,
        entry.is_socket,
        entry.is_block_device,
        entry.is_char_device,
    );
    if ctx.use_color {
        icon.colored()
    } else {
        icon.plain()
    }
}

/// Compute column widths shared by header and rows.
fn compute_widths<'a>(
    entries: impl Iterator<Item = &'a FileEntry>,
    opts: &LongOpts,
    ctx: &Ctx,
    user_cache: &mut HashMap<u32, String>,
    group_cache: &mut HashMap<u32, String>,
) -> (LongWidths, usize) {
    let collected: Vec<&FileEntry> = entries.collect();

    let w = LongWidths {
        inode: if opts.show_inode {
            collected
                .iter()
                .map(|e| e.inode.to_string().len())
                .max()
                .unwrap_or(1)
        } else {
            0
        },
        blocks: if opts.show_blocks {
            collected
                .iter()
                .map(|e| {
                    format::allocated_units(e.blocks, ctx.block_size)
                        .to_string()
                        .len()
                })
                .max()
                .unwrap_or(1)
        } else {
            0
        },
        nlink: collected
            .iter()
            .map(|e| e.nlink.to_string().len())
            .max()
            .unwrap_or(1),
        owner: if opts.show_owner {
            collected
                .iter()
                .map(|e| {
                    if opts.numeric_ids {
                        e.uid.to_string().len()
                    } else {
                        entry::get_username(e.uid, user_cache).len()
                    }
                })
                .max()
                .unwrap_or(1)
        } else {
            0
        },
        group: if opts.show_group {
            collected
                .iter()
                .map(|e| {
                    if opts.numeric_ids {
                        e.gid.to_string().len()
                    } else {
                        entry::get_groupname(e.gid, group_cache).len()
                    }
                })
                .max()
                .unwrap_or(1)
        } else {
            0
        },
        size: collected
            .iter()
            .map(|e| {
                format::display_size(
                    format::effective_size(e, opts.total_size),
                    opts.human_readable,
                    opts.si,
                    opts.block_size,
                )
                .len()
            })
            .max()
            .unwrap_or(1),
        time: collected
            .iter()
            .map(|e| format::format_time_styled(e.time_of(opts.time_kind), &opts.time_style).len())
            .max()
            .unwrap_or(12),
    };

    let context_width = if opts.show_context {
        collected
            .iter()
            .map(|e| format::selinux_context(&e.path).len())
            .max()
            .unwrap_or(1)
    } else {
        0
    };

    (w, context_width)
}

fn time_label(kind: &crate::entry::TimeKind) -> &'static str {
    match kind {
        crate::entry::TimeKind::Modified => "Modified",
        crate::entry::TimeKind::Accessed => "Accessed",
        crate::entry::TimeKind::Changed => "Changed",
    }
}

/// Header row for long listings (--header).
fn long_header(opts: &LongOpts, w: &LongWidths) -> String {
    let mut h = String::with_capacity(80);

    if opts.show_inode {
        h.push_str(&format!("{:>width$} ", "Inode", width = w.inode.max(5)));
    }
    if opts.show_blocks {
        h.push_str(&format!("{:>width$} ", "Blocks", width = w.blocks.max(6)));
    }
    if opts.show_icons {
        h.push_str("   ");
    }
    h.push_str("Mode");
    h.push_str(&format!(" {:>width$}", "Links", width = w.nlink.max(5)));
    if opts.show_context {
        h.push_str(&format!(
            " {:<width$}",
            "Context",
            width = opts.context_width.max(7)
        ));
    }
    if opts.show_owner {
        h.push_str(&format!(" {:<width$}", "User", width = w.owner.max(4)));
    }
    if opts.show_group {
        h.push_str(&format!(" {:<width$}", "Group", width = w.group.max(5)));
    }
    if opts.show_author {
        h.push_str(&format!(" {:<width$}", "Author", width = w.owner.max(6)));
    }
    h.push_str(&format!(" {:>width$}", "Size", width = w.size.max(4)));
    h.push_str(&format!(
        " {:<width$}",
        time_label(&opts.time_kind),
        width = w.time.max(8)
    ));
    h.push_str(" Name");
    h
}

/// Print entries in long format.
fn print_long(ctx: &Ctx, out: &mut impl Write, entries: &[FileEntry]) -> io::Result<()> {
    let mut opts = ctx.long_opts();
    let mut user_cache: HashMap<u32, String> = HashMap::new();
    let mut group_cache: HashMap<u32, String> = HashMap::new();

    let (widths, context_width) = compute_widths(
        entries.iter(),
        &opts,
        ctx,
        &mut user_cache,
        &mut group_cache,
    );
    opts.context_width = context_width;

    if ctx.args.header {
        writeln!(out, "{}", long_header(&opts, &widths))?;
    }

    for entry in entries {
        let icon_str = if ctx.show_icons {
            icon_for(ctx, entry)
        } else {
            String::new()
        };

        let quoted = format::quote_name(&entry.name, ctx.quoting);
        let mut line = format::format_long_entry(
            entry,
            &icon_str,
            &opts,
            &quoted,
            ctx.hyperlink,
            &mut user_cache,
            &mut group_cache,
            &widths,
        );

        if ctx.args.classify {
            line.push_str(format::classify_indicator(entry, true));
        } else if ctx.args.slash_dirs && entry.is_dir {
            line.push('/');
        }

        if ctx.args.git {
            if let Some(ref status) = entry.git_status {
                let marker = status.marker(ctx.use_color);
                if !marker.is_empty() {
                    line.push(' ');
                    line.push_str(marker);
                }
            }
        }

        writeln!(out, "{}", line)?;
    }

    Ok(())
}

/// Dim summary line with branch and change counts.
fn write_git_summary(ctx: &Ctx, out: &mut impl Write, repo: &GitRepo) -> io::Result<()> {
    if let Some(summary) = git::summarize(repo) {
        let text = summary.compact();
        if ctx.use_color {
            writeln!(out, "\x1b[2m{}\x1b[0m", text)?;
        } else {
            writeln!(out, "{}", text)?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Tree view
// ---------------------------------------------------------------------------

struct TreeRow {
    entry: FileEntry,
    prefix: String,
    connector: String,
}

/// Tree-mode driver: collects the whole tree first so long-format columns align.
pub fn run_tree(args: &Args) -> io::Result<()> {
    let ctx = Ctx::new(args);
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());

    for path_str in &args.paths {
        let path = Path::new(path_str);
        if !path.exists() {
            eprintln!(
                "lsf: cannot access '{}': No such file or directory",
                path_str
            );
            continue;
        }

        let git_repo = if args.git {
            git::load_git_status(path)
        } else {
            None
        };

        let mut visited: VisitedSet = VisitedSet::new();
        let mut rows: Vec<TreeRow> = Vec::new();
        collect_tree(
            &ctx,
            path,
            "",
            "",
            0,
            git_repo.as_ref(),
            &mut visited,
            &mut rows,
        )?;

        let long_render = if args.is_long() {
            let mut o = ctx.long_opts();
            let mut user_cache: HashMap<u32, String> = HashMap::new();
            let mut group_cache: HashMap<u32, String> = HashMap::new();
            let iter = rows.iter().map(|r| &r.entry);
            let (widths, cw) = compute_widths(iter, &o, &ctx, &mut user_cache, &mut group_cache);
            o.context_width = cw;
            Some((o, widths))
        } else {
            None
        };

        if let Some((ref o, ref widths)) = long_render {
            writeln!(out, "{}", long_header(o, widths))?;
        }

        let mut user_cache: HashMap<u32, String> = HashMap::new();
        let mut group_cache: HashMap<u32, String> = HashMap::new();

        for row in &rows {
            write!(
                out,
                "{}",
                render_tree_row(
                    &ctx,
                    row,
                    git_repo.as_ref(),
                    &long_render,
                    &mut user_cache,
                    &mut group_cache,
                )
            )?;
        }
    }

    out.flush()?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn collect_tree(
    ctx: &Ctx,
    path: &Path,
    prefix: &str,
    connector: &str,
    depth: usize,
    git_repo: Option<&GitRepo>,
    visited: &mut VisitedSet,
    rows: &mut Vec<TreeRow>,
) -> io::Result<()> {
    let follow = ctx.args.dereference;
    let mut entry = FileEntry::from_path(path, follow)?;
    entry.name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());

    if let Some(repo) = git_repo {
        entry.git_status = Some(repo.status_for(path));
    }

    // Guard against symlink loops when descending into directories
    if entry.is_dir && !mark_dir_checked(visited, path) {
        return Ok(());
    }

    rows.push(TreeRow {
        prefix: prefix.to_string(),
        connector: connector.to_string(),
        entry,
    });

    // Never descend through symlinks unless -L was given
    let is_real_dir = std::fs::symlink_metadata(path)
        .map(|m| m.is_dir())
        .unwrap_or(false);
    if !is_real_dir {
        return Ok(());
    }

    if let Some(max_depth) = ctx.args.max_depth {
        if depth >= max_depth {
            return Ok(());
        }
    }

    if let Ok(children) = entry::read_directory(path, &ctx.args) {
        let mut children = children;
        entry::sort_entries(&mut children, &ctx.args);

        let visible: Vec<FileEntry> = children
            .iter()
            .filter(|c| c.name != "." && c.name != "..")
            .cloned()
            .collect();

        let len = visible.len();
        for (i, child) in visible.into_iter().enumerate() {
            let child_is_last = i == len - 1;
            let child_prefix = if depth == 0 {
                String::new()
            } else {
                format!("{}{}", prefix, if child_is_last { "    " } else { "│   " })
            };
            let child_connector = if child_is_last {
                "└── "
            } else {
                "├── "
            };

            collect_tree(
                ctx,
                &child.path,
                &child_prefix,
                child_connector,
                depth + 1,
                git_repo,
                visited,
                rows,
            )?;
        }
    }

    Ok(())
}

/// Mark a directory as visited; returns false when it was already visited.
fn mark_dir_checked(visited: &mut VisitedSet, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match std::fs::symlink_metadata(path) {
        Ok(meta) => visited.insert((meta.dev(), meta.ino())),
        Err(_) => true,
    }
}

#[allow(clippy::too_many_arguments)]
fn render_tree_row(
    ctx: &Ctx,
    row: &TreeRow,
    git_repo: Option<&GitRepo>,
    long: &Option<(LongOpts, LongWidths)>,
    user_cache: &mut HashMap<u32, String>,
    group_cache: &mut HashMap<u32, String>,
) -> String {
    let entry = &row.entry;

    let icon_str = if ctx.show_icons {
        format!("{} ", icon_for(ctx, entry))
    } else {
        String::new()
    };

    let meta_prefix = match long {
        Some((opts, widths)) => {
            format::long_meta_prefix(entry, &icon_str, opts, user_cache, group_cache, widths)
        }
        None => String::new(),
    };

    let quoted = format::quote_name(&entry.name, ctx.quoting);
    let colored_name = format::colorize_filename_named(entry, &quoted, ctx.use_color);
    let linked_name = format::hyperlink_wrap(&entry.path, &colored_name, ctx.hyperlink);

    let classify = if ctx.args.classify {
        format::classify_indicator(entry, true).to_string()
    } else if ctx.args.slash_dirs && entry.is_dir {
        "/".to_string()
    } else {
        String::new()
    };

    let mut symlink_part = String::new();
    if entry.is_symlink && ctx.args.is_long() {
        if let Some(ref target) = entry.symlink_target {
            symlink_part.push_str(" -> ");
            let qt = format::quote_name(target, ctx.quoting);
            if ctx.use_color {
                symlink_part.push_str(&format!("\x1b[36m{}\x1b[0m", qt));
            } else {
                symlink_part.push_str(&qt);
            }
        }
    }

    let git_marker = if ctx.args.git {
        git_repo
            .map(|repo| repo.status_for(&entry.path))
            .or(entry.git_status)
            .map(|status| {
                let m = status.marker(ctx.use_color);
                if m.is_empty() {
                    String::new()
                } else {
                    format!(" {}", m)
                }
            })
            .unwrap_or_default()
    } else {
        String::new()
    };

    let newline = if ctx.terminator == '\n' { "\n" } else { "\0" };

    format!(
        "{}{}{}{}{}{}{}{}",
        meta_prefix,
        row.prefix,
        row.connector,
        icon_str,
        linked_name,
        classify,
        symlink_part,
        git_marker
    ) + newline
}
