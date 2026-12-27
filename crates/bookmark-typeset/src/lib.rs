//! Book typography, without any dependency on the interface.
//!
//! ```text
//! Markdown ──parse──▶ blocks ──typeset──▶ lines ──paginate──▶ pages ──render──▶ pixels
//! ```
//!
//! Layout works in page units ([`PAGE_WIDTH`] × [`PAGE_HEIGHT`]) and never depends on the
//! size of the window: a page always holds the same words, like a printed one. Rendering
//! multiplies by the scale of the screen, so text is sharp at any size.

mod breaking;
mod cover;
pub mod fonts;
mod markdown;
mod page;
mod paginate;
mod print;
mod render;
mod surface;
mod typesetter;

pub use cover::{Cover, PALETTES, Palette};
pub use image::RgbaImage;
pub use markdown::{Block, BlockKind, Text, parse};
pub use page::{Page, Rect, Side};
pub use print::{FontId, GlyphRun, PlacedGlyph, Sheet};
pub use render::{Color, PageLook, Place, swap_red_and_blue};
pub use typesetter::{
    BookFont, Closing, Entry, Format, Images, Margins, NoImages, Opening, PageStyle, Typesetter,
};

pub const PAGE_WIDTH: f32 = 480.0;
pub const PAGE_HEIGHT: f32 = 690.0;
