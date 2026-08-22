use std::path::PathBuf;

/// Path of the default-args configuration file, e.g. ~/.config/lsf/lsf.conf.
pub fn config_file() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("lsf").join("lsf.conf"))
}

/// Load default CLI arguments from the config file.
///
/// Each non-empty, non-comment line contains whitespace-separated arguments
/// that are prepended to the command line (CLI flags win).
pub fn default_args() -> Vec<String> {
    let Some(path) = config_file() else {
        return Vec::new();
    };
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        for arg in line.split_whitespace() {
            if arg == "--no-config" {
                continue;
            }
            out.push(arg.to_string());
        }
    }
    out
}
