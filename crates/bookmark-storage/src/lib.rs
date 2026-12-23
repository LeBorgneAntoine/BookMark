//! File-system and operating-system implementations of the core ports.

mod atomic;
mod books;
mod secrets;
mod settings;

pub use books::FileBookStore;
pub use secrets::KeyringSecretStore;
pub use settings::FileSettingsStore;
