use std::path::PathBuf;

use bookmark_core::{Error, Result};
use directories::{ProjectDirs, UserDirs};

/// Overrides every folder below. Used by development and automated tests.
const DATA_DIR_VARIABLE: &str = "BOOKMARK_DATA_DIR";

const SECRETS: &str = if cfg!(debug_assertions) { "BookMark (development)" } else { "BookMark" };

pub struct Paths {
    /// Books live in the author's documents: they belong to the author, and uninstalling
    /// the application must not touch them.
    pub library: PathBuf,
    pub skills: PathBuf,
    /// Settings, session and the single-instance lock.
    pub config: PathBuf,
    pub logs: PathBuf,
    /// The name the API key is kept under. A separate data folder never shares the real key.
    pub secrets: &'static str,
}

impl Paths {
    pub fn resolve() -> Result<Self> {
        if let Some(root) = std::env::var_os(DATA_DIR_VARIABLE).map(PathBuf::from) {
            return Ok(Self {
                library: root.join("Books"),
                skills: root.join("Skills"),
                logs: root.join("logs"),
                config: root,
                secrets: "BookMark (separate data)",
            });
        }
        let missing = || Error::Storage("this account has no home folder".into());
        let project = ProjectDirs::from("", "", "BookMark").ok_or_else(missing)?;
        let user = UserDirs::new().ok_or_else(missing)?;
        let documents = user.document_dir().unwrap_or(user.home_dir()).join("BookMark");
        Ok(Self {
            library: documents.join("Books"),
            skills: documents.join("Skills"),
            config: project.config_dir().to_owned(),
            logs: project.data_dir().join("logs"),
            secrets: SECRETS,
        })
    }
}
