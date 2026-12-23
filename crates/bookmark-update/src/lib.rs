//! In-app updates.
//!
//! A small manifest next to the latest release says which version it is and where its
//! installer is. The installer is only started after its minisign signature was checked
//! against the public key built into the application, so neither the network nor the
//! download server has to be trusted.

use std::{io::Write as _, path::PathBuf, time::Duration};

use base64::{Engine as _, prelude::BASE64_STANDARD};
use futures_util::StreamExt as _;
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// An installer larger than this is not ours.
const MAX_SIZE: u64 = 400 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum Error {
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("the update manifest is not valid: {0}")]
    Manifest(String),
    #[error("the update is not signed by BookMark")]
    Signature,
    #[error("the update could not be saved or started: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Contents of `latest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: Version,
    #[serde(default)]
    pub notes: String,
    pub url: String,
    /// The `.sig` file written by the signing tool.
    pub signature: String,
}

/// An installer whose signature was verified.
#[derive(Debug)]
pub struct Installer {
    path: PathBuf,
}

pub struct Updater {
    client: reqwest::Client,
    manifest: String,
    key: PublicKey,
    current: Version,
}

impl Updater {
    /// `key` is the base64 form of a minisign public key file.
    pub fn new(manifest: impl Into<String>, key: &str, current: &str) -> Result<Self> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .user_agent(concat!("BookMark/", env!("CARGO_PKG_VERSION")))
            .build()?;
        let key = decode(key).and_then(|key| PublicKey::decode(&key).ok());
        let current = Version::parse(current).map_err(|e| Error::Manifest(e.to_string()))?;
        Ok(Self { client, manifest: manifest.into(), key: key.ok_or(Error::Signature)?, current })
    }

    /// The latest release, if it is newer than the running version.
    pub async fn check(&self) -> Result<Option<Release>> {
        let response = self.client.get(&self.manifest).send().await?.error_for_status()?;
        let release: Release = serde_json::from_slice(&response.bytes().await?)
            .map_err(|error| Error::Manifest(error.to_string()))?;
        Ok((release.version > self.current).then_some(release))
    }

    /// Downloads and verifies an installer. `progress` receives values from 0 to 1.
    pub async fn download(
        &self,
        release: &Release,
        mut progress: impl FnMut(f32),
    ) -> Result<Installer> {
        let signature = decode(&release.signature)
            .and_then(|text| Signature::decode(&text).ok())
            .ok_or(Error::Signature)?;
        // The signed comment names the file. Without this check, an old installer could be
        // passed off as a new version.
        let version = format!("_{}_", release.version);
        if !signature.trusted_comment().contains(&version) {
            return Err(Error::Signature);
        }

        let response = self.client.get(&release.url).send().await?.error_for_status()?;
        let total = response.content_length();
        if total.is_some_and(|total| total > MAX_SIZE) {
            return Err(Error::Manifest("the installer is too large".into()));
        }
        let mut bytes = Vec::with_capacity(total.unwrap_or(0) as usize);
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            bytes.extend_from_slice(&chunk?);
            if bytes.len() as u64 > MAX_SIZE {
                return Err(Error::Manifest("the installer is too large".into()));
            }
            if let Some(total) = total.filter(|total| *total > 0) {
                progress((bytes.len() as f32 / total as f32).min(1.0));
            }
        }
        self.key.verify(&bytes, &signature, false).map_err(|_| Error::Signature)?;

        // A folder of its own, so no other file can be picked up by the installer.
        let folder = tempfile::Builder::new().prefix("bookmark-update-").tempdir()?.keep();
        let path = folder.join(format!("BookMark_{}_setup.exe", release.version));
        let mut file = std::fs::File::create_new(&path)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        tracing::info!(version = %release.version, "update downloaded");
        Ok(Installer { path })
    }
}

impl Installer {
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Starts the installer, which waits for the application to close, replaces it and
    /// opens it again. The caller must quit right after.
    pub fn start(&self) -> Result<()> {
        // Passive (a progress bar and nothing to answer), then restart.
        std::process::Command::new(&self.path).args(["/P", "/R"]).spawn()?;
        Ok(())
    }
}

fn decode(base64: &str) -> Option<String> {
    String::from_utf8(BASE64_STANDARD.decode(base64.trim()).ok()?).ok()
}
