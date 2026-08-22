mod cli;
mod colors;
mod config;
mod entry;
mod format;
mod git;
mod grid;
mod icons;
mod output;
mod selinux;

use std::io::{self, Write};
use std::process;

use clap::Parser;

use cli::Args;

fn main() {
    let args = load_args();

    if args.help {
        use clap::CommandFactory;
        let mut cmd = Args::command();
        let _ = cmd.print_help();
        let _ = io::stdout().flush();
        return;
    }
    if args.print_version {
        println!("lsf {}", env!("CARGO_PKG_VERSION"));
        let _ = io::stdout().flush();
        return;
    }

    // Handle tree mode separately
    if args.tree {
        if let Err(e) = output::run_tree(&args) {
            if e.kind() == io::ErrorKind::BrokenPipe {
                process::exit(0);
            }
            eprintln!("lsf: {}", e);
            process::exit(1);
        }
        return;
    }

    // Normal listing
    if let Err(e) = output::run(&args) {
        if e.kind() == io::ErrorKind::BrokenPipe {
            process::exit(0);
        }
        eprintln!("lsf: {}", e);
        process::exit(1);
    }
}

/// Merge default args from the config file with the real command line.
/// The config file's arguments are prepended, so explicit CLI flags win.
fn load_args() -> Args {
    let mut argv: Vec<String> = vec!["lsf".to_string()];
    let cli_args: Vec<String> = std::env::args().skip(1).collect();
    let no_config = cli_args.iter().any(|a| a == "--no-config");

    if !no_config {
        argv.extend(config::default_args());
    }
    argv.extend(cli_args);

    Args::parse_from(argv)
}
