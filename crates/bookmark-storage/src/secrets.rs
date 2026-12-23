use bookmark_core::{Error, Result, ports::SecretStore};
use keyring::Entry;

/// Windows Credential Manager, macOS Keychain or the Secret Service on Linux.
pub struct KeyringSecretStore {
    service: String,
}

impl KeyringSecretStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self { service: service.into() }
    }

    fn entry(&self) -> Result<Entry> {
        Entry::new(&self.service, "openrouter-api-key").map_err(Error::storage)
    }
}

impl SecretStore for KeyringSecretStore {
    fn api_key(&self) -> Result<Option<String>> {
        match self.entry()?.get_password() {
            Ok(key) => Ok(Some(key)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(Error::storage(error)),
        }
    }

    fn set_api_key(&self, key: &str) -> Result<()> {
        self.entry()?.set_password(key).map_err(Error::storage)
    }

    fn delete_api_key(&self) -> Result<()> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(Error::storage(error)),
        }
    }
}
