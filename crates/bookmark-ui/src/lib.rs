//! Interface kit. Everything here is reusable: no text, no domain types, no storage.
//!
//! - [`theme`]: colours and motion, applied to every component at once.
//! - [`controls`]: small stateless building blocks.
//! - [`book`]: books drawn in three dimensions.
//! - [`icons`]: the only icons bundled with the application.

pub mod book;
pub mod choice;
pub mod controls;
pub mod icons;
pub mod motion;
pub mod theme;
mod window;

pub use choice::{Choice, ChoiceEvent, ChoiceState, Dropdown, choose};
pub use controls::*;
pub use gpui_kit_assets::IconName;
pub use icons::Icons;
pub use theme::{ActiveTokens, Tokens};
pub use window::TopBar;
