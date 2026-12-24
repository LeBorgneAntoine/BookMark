//! Books in three dimensions, without a 3D engine.
//!
//! GPUI draws upright rectangles. A cover seen at an angle on the shelf is cut into narrow
//! columns, each a slice of one image with its own height: [`shape`] and [`paint`]. [`standing`]
//! carries it from there to the reader.
//!
//! A page that turns bends in every direction, so it is drawn here, pixel by pixel, for
//! every frame. [`flight`] is how it moves, [`sheet`] the shape it takes, [`raster`] its
//! picture with its [`shadow`], [`board`] what makes a cover thicker than paper, and
//! [`turning`] brings that picture to the window.

mod board;
mod flight;
mod paint;
mod raster;
mod shadow;
mod shape;
mod sheet;
mod shelf;
mod standing;
mod turning;

pub use board::{LIP, RIM};
pub use flight::{Flight, Material};
pub use paint::{OpenBook, paint_page};
pub use shelf::ShelfBook;
pub use standing::{FACING, ShelfPlace, Standing};
pub use turning::{Place, Print, TurningSheet};
