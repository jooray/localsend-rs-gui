//! The settings file (`config.toml`) and the places the app keeps its state.

use crate::util::default_alias;
use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DEFAULT_PORT: u16 = 53317;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    System,
    Dark,
    Light,
}

/// A device the user chose to trust: its transfers are accepted without a prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trusted {
    pub fingerprint: String,
    pub alias: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The name other devices see.
    pub alias: String,
    pub port: u16,
    pub download_dir: PathBuf,
    /// Serve HTTPS (the default of every LocalSend app). Plain HTTP is only
    /// for peers that cannot do TLS.
    pub https: bool,
    pub theme: ThemeChoice,
    /// A PIN senders must enter before they can send here. Empty: none.
    pub pin: String,
    /// Accept transfers from trusted devices without asking.
    pub auto_accept_trusted: bool,
    pub trusted: Vec<Trusted>,
    /// Addresses added by hand; probed at start-up.
    pub manual_hosts: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            alias: default_alias(),
            port: DEFAULT_PORT,
            download_dir: default_download_dir(),
            https: true,
            theme: ThemeChoice::System,
            pin: String::new(),
            auto_accept_trusted: true,
            trusted: Vec::new(),
            manual_hosts: Vec::new(),
        }
    }
}

pub fn default_download_dir() -> PathBuf {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The directory of `config.toml` and `identity.pem`. `LOCALSEND_GUI_CONFIG_DIR`
/// overrides it (handy for running two instances).
pub fn config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("LOCALSEND_GUI_CONFIG_DIR") {
        return PathBuf::from(dir);
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("localsend-gui")
}

impl Config {
    pub fn load(dir: &Path) -> anyhow::Result<Self> {
        let path = dir.join("config.toml");
        match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).with_context(|| format!("invalid {}", path.display())),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err).with_context(|| format!("cannot read {}", path.display())),
        }
    }

    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join("config.toml");
        let tmp = dir.join("config.toml.tmp");
        std::fs::write(&tmp, toml::to_string_pretty(self)?)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    pub fn is_trusted(&self, fingerprint: &str) -> bool {
        self.trusted.iter().any(|t| t.fingerprint.eq_ignore_ascii_case(fingerprint))
    }

    pub fn trust(&mut self, fingerprint: &str, alias: &str) {
        if !self.is_trusted(fingerprint) {
            self.trusted.push(Trusted { fingerprint: fingerprint.to_string(), alias: alias.to_string() });
        }
    }

    /// The PIN to require, if any.
    pub fn pin(&self) -> Option<String> {
        let pin = self.pin.trim();
        (!pin.is_empty()).then(|| pin.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_and_fills_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Config::load(dir.path()).unwrap().port, DEFAULT_PORT);
        let mut config = Config { alias: "Test".into(), port: 4000, ..Config::default() };
        config.trust("ABC", "Phone");
        config.trust("abc", "Phone again");
        config.save(dir.path()).unwrap();
        let loaded = Config::load(dir.path()).unwrap();
        assert_eq!(loaded.alias, "Test");
        assert_eq!(loaded.port, 4000);
        assert_eq!(loaded.trusted.len(), 1);
        assert!(loaded.is_trusted("abc"));
        std::fs::write(dir.path().join("config.toml"), "alias = \"Only\"\n").unwrap();
        let partial = Config::load(dir.path()).unwrap();
        assert_eq!(partial.alias, "Only");
        assert!(partial.https);
    }

    #[test]
    fn empty_pin_means_none() {
        let mut c = Config::default();
        assert_eq!(c.pin(), None);
        c.pin = " 1234 ".into();
        assert_eq!(c.pin().as_deref(), Some("1234"));
    }
}
