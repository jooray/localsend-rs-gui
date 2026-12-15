//! Small helpers: byte formatting and collision-free file creation.

use localsend::util::filename;
use std::path::{Path, PathBuf};

/// Decimal units, like the official apps: 1 MB = 1000 kB.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "kB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    match unit {
        0 => format!("{bytes} B"),
        _ => format!("{value:.1} {}", UNITS[unit]),
    }
}

/// Creates an empty file in `dir` for `file_name`, appending ` (1)`, ` (2)`, ...
/// before the extension on collisions, and returns its path.
///
/// Creating the file reserves the name, so uploads running at the same time
/// never share a path. `file_name` comes from the sender and is untrusted: it
/// is sanitised for the local filesystem, so it can neither escape `dir` nor
/// carry illegal characters. A sender's folder structure (`dir/sub/a.txt`) is
/// kept below `dir`.
pub fn create_unique(dir: &Path, file_name: &str) -> std::io::Result<PathBuf> {
    let rules = filename::Rules::current();
    // Every segment is sanitised on its own; `.`, `..` and empty segments are
    // dropped, so the result can only be below `dir`.
    let mut segments: Vec<String> = file_name
        .split(['/', '\\'])
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .map(|s| filename::sanitize(s, rules))
        .collect();
    if segments.is_empty() {
        segments.push(filename::sanitize("", rules));
    }
    let name = segments.pop().unwrap();
    let mut parent = dir.to_path_buf();
    parent.extend(&segments);
    std::fs::create_dir_all(&parent)?;

    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name.as_str(), String::new()),
    };
    let mut path = parent.join(&name);
    let mut i = 0;
    loop {
        match std::fs::File::create_new(&path) {
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                i += 1;
                path = parent.join(format!("{stem} ({i}){extension}"));
            }
            result => return result.map(|_| path),
        }
    }
}

/// The default device name: the host name, or "LocalSend" when unknown.
pub fn default_alias() -> String {
    let host = gethostname::gethostname().to_string_lossy().into_owned();
    let host = host.split('.').next().unwrap_or("").trim().to_string();
    if host.is_empty() {
        "LocalSend".to_string()
    } else {
        host
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bytes() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(999), "999 B");
        assert_eq!(format_bytes(1500), "1.5 kB");
        assert_eq!(format_bytes(2_000_000), "2.0 MB");
    }

    #[test]
    fn create_unique_never_overwrites_and_never_escapes() {
        let dir = tempfile::tempdir().unwrap();
        let a = create_unique(dir.path(), "a.txt").unwrap();
        let b = create_unique(dir.path(), "a.txt").unwrap();
        assert_ne!(a, b);
        assert_eq!(b.file_name().unwrap(), "a (1).txt");
        let evil = create_unique(dir.path(), "../../etc/evil").unwrap();
        assert!(evil.starts_with(dir.path()));
        let nested = create_unique(dir.path(), "folder/sub/x.bin").unwrap();
        assert!(nested.starts_with(dir.path().join("folder")));
    }
}
