//! Books in three dimensions, without a 3D engine.
//!
//! GPUI draws rectangles. A page that bends, or a cover seen at an angle, is cut into
//! narrow upright columns, each a slice of one image with its own height. The geometry is
//! in [`shape`], free of any interface code, and [`paint`] turns it into rectangles.

mod paint;
pub mod shape;
mod shelf;

pub use paint::{Faces, OpenBook, leaf_shadows, paint_leaf, paint_page};
pub use shelf::ShelfBook;
