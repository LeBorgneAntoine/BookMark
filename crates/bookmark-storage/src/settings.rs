use std::path::PathBuf;

use bookmark_core::{Error, Result, ports::SettingsStore, settings::Settings};

use crate::atomic;

pub struct FileSettingsStore {
    path: PathBuf,
}

impl FileSettingsStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

impl SettingsStore for FileSettingsStore {
    /// An unreadable file is set aside instead of blocking the application.
    fn load(&self) -> Result<Settings> {
        match atomic::read_json_or_default::<Settings>(&self.path) {
            Ok(settings) => Ok(settings.normalized()),
            Err(error) => {
                tracing::warn!(%error, "settings could not be read, using defaults");
                let backup = self.path.with_extension("invalid.json");
                std::fs::rename(&self.path, backup).map_err(Error::storage)?;
                Ok(Settings::default())
            }
        }
    }

    fn save(&self, settings: &Settings) -> Result<()> {
        atomic::write_json(&self.path, settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileSettingsStore::new(dir.path().join("settings.json"));
        let mut settings = store.load().unwrap();
        settings.book.font_size = 21;
        store.save(&settings).unwrap();
        assert_eq!(store.load().unwrap(), settings);
    }

    #[test]
    fn a_corrupt_file_is_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, "{ nope").unwrap();
        let store = FileSettingsStore::new(&path);
        assert_eq!(store.load().unwrap(), Settings::default());
        assert!(dir.path().join("settings.invalid.json").exists());
    }
}
