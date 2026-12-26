//! Pictures as JPEG: every reader shows it, and a book of illustrations stays small enough
//! to send.

use bookmark_core::{Error, Result};
use bookmark_typeset::{Cover, PAGE_HEIGHT, RgbaImage, Typesetter};
use image::{RgbImage, codecs::jpeg::JpegEncoder};

/// Height that shops and e-readers ask for.
const COVER_HEIGHT: f32 = 1600.0;
const QUALITY: u8 = 88;

/// The cover of a book, for [`crate::Info::cover`].
pub fn cover(typesetter: &mut Typesetter, cover: &Cover<'_>) -> Result<Vec<u8>> {
    jpeg(&typesetter.cover(cover, COVER_HEIGHT / PAGE_HEIGHT))
}

/// Encodes a picture. What is transparent becomes white, like the paper.
pub(crate) fn jpeg(picture: &RgbaImage) -> Result<Vec<u8>> {
    let (width, height) = picture.dimensions();
    let opaque = RgbImage::from_fn(width, height, |x, y| {
        let [r, g, b, a] = picture.get_pixel(x, y).0.map(u16::from);
        let over = |value: u16| ((value * a + 255 * (255 - a) + 127) / 255) as u8;
        image::Rgb([over(r), over(g), over(b)])
    });
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, QUALITY)
        .encode_image(&opaque)
        .map_err(Error::storage)?;
    Ok(bytes)
}
