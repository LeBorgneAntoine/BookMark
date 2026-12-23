use std::{fs, io::Write, path::Path, thread, time::Duration};

use bookmark_core::{Error, Result};
use serde::{Serialize, de::DeserializeOwned};

/// Replaces a file in one step, so a crash never leaves it half written.
pub fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or_else(|| Error::Storage("path without parent".into()))?;
    fs::create_dir_all(parent).map_err(Error::storage)?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(Error::storage)?;
    file.write_all(bytes).and_then(|()| file.as_file().sync_all()).map_err(Error::storage)?;

    // Sync clients and antivirus software hold files open for a moment on Windows.
    for delay in [20, 80, 250] {
        match file.persist(path) {
            Ok(_) => return Ok(()),
            Err(error) => file = error.file,
        }
        thread::sleep(Duration::from_millis(delay));
    }
    file.persist(path).map(|_| ()).map_err(Error::storage)
}

pub fn write_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<()> {
    write(path, &serde_json::to_vec_pretty(value).map_err(Error::storage)?)
}

pub fn read_json<T: DeserializeOwned>(path: &Path, what: &'static str) -> Result<T> {
    serde_json::from_slice(&read(path, what)?).map_err(Error::storage)
}

/// Like [`read_json`], with a default when the file does not exist yet.
pub fn read_json_or_default<T: DeserializeOwned + Default>(path: &Path) -> Result<T> {
    match read_json(path, "file") {
        Err(Error::NotFound { .. }) => Ok(T::default()),
        other => other,
    }
}

pub fn read(path: &Path, what: &'static str) -> Result<Vec<u8>> {
    fs::read(path).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => Error::NotFound { what },
        _ => Error::storage(error),
    })
}
