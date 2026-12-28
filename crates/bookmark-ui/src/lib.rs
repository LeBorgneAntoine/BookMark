//! Interface kit. Everything here is reusable: no text, no domain types, no storage.
//!
//! - [`theme`]: colours and motion, applied to every component at once.
//! - [`controls`]: small stateless building blocks.
//! - [`chart`]: figures and bars.
//! - [`book`]: books drawn in three dimensions.
//! - [`spotlight`]: a light on one thing of the window, for guided tours.
//! - [`icons`]: the only icons bundled with the application.

pub mod book;
pub mod chart;
pub mod choice;
pub mod controls;
pub mod icons;
pub mod motion;
pub mod spotlight;
pub mod theme;
mod window;

pub use chart::{Bar, Bars, figure, meter};
pub use choice::{Choice, ChoiceEvent, ChoiceState, Dropdown, choose};
pub use controls::*;
pub use gpui_kit_assets::IconName;
pub use icons::Icons;
pub use spotlight::{Spotlight, landmark};
pub use theme::{ActiveTokens, Tokens};
pub use window::TopBar;
