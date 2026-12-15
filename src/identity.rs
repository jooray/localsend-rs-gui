//! This device's identity: a self-signed certificate whose SHA-256
//! fingerprint identifies the device to its peers. Persisted as
//! `identity.pem` so pairings survive restarts.

use anyhow::Context;
use localsend::crypto::cert::fingerprint_from_cert_der;
use std::path::Path;

#[derive(Clone)]
pub struct Identity {
    pub cert_pem: String,
    pub key_pem: String,
    pub fingerprint: String,
}

impl Identity {
    pub fn load_or_generate(dir: &Path) -> anyhow::Result<Self> {
        let path = dir.join("identity.pem");
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::from_pem(&text).with_context(|| {
                format!("invalid identity file {} (delete it to create a new one)", path.display())
            }),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let identity = Self::generate()?;
                std::fs::create_dir_all(dir)?;
                identity.save(&path).with_context(|| format!("cannot save {}", path.display()))?;
                Ok(identity)
            }
            Err(err) => Err(err).context(format!("cannot read {}", path.display())),
        }
    }

    /// A throw-away identity that is never written to disk (tests).
    pub fn generate() -> anyhow::Result<Self> {
        let cert = localsend::crypto::cert::generate_self_signed()?;
        Ok(Self {
            fingerprint: cert.fingerprint,
            cert_pem: cert.certificate_pem,
            key_pem: cert.private_key_pem,
        })
    }

    pub fn from_pem(text: &str) -> anyhow::Result<Self> {
        let blocks = pem::parse_many(text)?;
        let cert = blocks
            .iter()
            .find(|block| block.tag() == "CERTIFICATE")
            .context("missing CERTIFICATE block")?;
        let key = blocks
            .iter()
            .find(|block| block.tag().ends_with("PRIVATE KEY"))
            .context("missing PRIVATE KEY block")?;
        Ok(Self {
            fingerprint: fingerprint_from_cert_der(cert.contents()),
            cert_pem: pem::encode(cert),
            key_pem: pem::encode(key),
        })
    }

    fn save(&self, path: &Path) -> anyhow::Result<()> {
        let contents = format!("{}{}", self.cert_pem, self.key_pem);
        #[cfg(unix)]
        {
            // The file holds the private key: owner-readable only.
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)?;
            file.write_all(contents.as_bytes())?;
        }
        #[cfg(not(unix))]
        std::fs::write(path, contents)?;
        Ok(())
    }
}
