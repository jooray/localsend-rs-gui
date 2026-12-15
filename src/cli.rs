//! The command line: `localsend-gui [--receive] [FILES...]`.

use std::path::PathBuf;

pub const USAGE: &str = "\
Usage: localsend-gui [OPTIONS] [FILES...]

A small desktop app for LocalSend (https://localsend.org).

  FILES...            Files or folders to send; pick a device in the window.
  -r, --receive       Open in receive mode: show this device as ready to receive.

Options:
      --alias NAME    Device name for this run (default: saved setting).
      --port PORT     Listen on this port for this run (default: 53317).
      --download DIR  Save received files here for this run.
      --config-dir D  Keep settings and identity in D (to run a second instance).
  -h, --help          Show this help.
  -V, --version       Show the version.

Environment: LOCALSEND_GUI_CONFIG_DIR; for documentation: LOCALSEND_GUI_SCREENSHOT=file.png,
LOCALSEND_GUI_DELAY=ms, LOCALSEND_GUI_SIZE=WxH, LOCALSEND_GUI_DEMO=main|request|settings|...

";

#[derive(Debug, Default, PartialEq)]
pub struct Args {
    pub receive: bool,
    pub files: Vec<PathBuf>,
    pub alias: Option<String>,
    pub port: Option<u16>,
    pub download: Option<PathBuf>,
    pub config_dir: Option<PathBuf>,
}

#[derive(Debug, PartialEq)]
pub enum Parsed {
    Run(Args),
    Help,
    Version,
}

pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Parsed, String> {
    let mut out = Args::default();
    let mut it = args.into_iter();
    let mut only_files = false;
    while let Some(arg) = it.next() {
        if only_files || !arg.starts_with('-') || arg == "-" {
            out.files.push(PathBuf::from(arg));
            continue;
        }
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--" => only_files = true,
            "-h" | "--help" => return Ok(Parsed::Help),
            "-V" | "--version" => return Ok(Parsed::Version),
            "-r" | "--receive" => out.receive = true,
            "--alias" => out.alias = Some(value("--alias")?),
            "--port" => {
                out.port = Some(value("--port")?.parse().map_err(|_| "--port needs a number from 1 to 65535".to_string())?);
            }
            "--download" => out.download = Some(PathBuf::from(value("--download")?)),
            "--config-dir" => out.config_dir = Some(PathBuf::from(value("--config-dir")?)),
            other => return Err(format!("unknown option {other}")),
        }
    }
    if out.receive && !out.files.is_empty() {
        return Err("--receive and files cannot be combined: files are sent, --receive only waits".into());
    }
    Ok(Parsed::Run(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Parsed, String> {
        parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn files_and_flags() {
        let Parsed::Run(a) = p(&["--alias", "Desk", "a.txt", "dir"]).unwrap() else { panic!() };
        assert_eq!(a.alias.as_deref(), Some("Desk"));
        assert_eq!(a.files, vec![PathBuf::from("a.txt"), PathBuf::from("dir")]);
        assert!(!a.receive);
    }

    #[test]
    fn receive_mode() {
        let Parsed::Run(a) = p(&["--receive"]).unwrap() else { panic!() };
        assert!(a.receive);
        assert!(p(&["-r", "a.txt"]).is_err());
    }

    #[test]
    fn double_dash_makes_dashed_names_files() {
        let Parsed::Run(a) = p(&["--", "-odd.txt"]).unwrap() else { panic!() };
        assert_eq!(a.files, vec![PathBuf::from("-odd.txt")]);
    }

    #[test]
    fn errors() {
        assert!(p(&["--nope"]).is_err());
        assert!(p(&["--port", "x"]).is_err());
        assert!(p(&["--alias"]).is_err());
        assert_eq!(p(&["-h"]).unwrap(), Parsed::Help);
    }
}
