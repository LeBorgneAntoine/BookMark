//! Pictures, made ready to be sent to a model and printed in a book.

use std::io::Cursor;

use image::{
    DynamicImage, ImageDecoder as _, ImageFormat, ImageReader, codecs::jpeg::JpegEncoder,
    imageops::FilterType,
};

use crate::Unreadable;

/// Longest side. More would cost tokens and show nothing new.
const LONGEST: u32 = 1600;
const QUALITY: u8 = 90;

/// Turns a picture upright, reduces it and writes it again. Nothing else that was in the file
/// is kept, such as the place a photograph was taken.
pub fn prepare(bytes: &[u8]) -> Result<Vec<u8>, Unreadable> {
    let format = image::guess_format(bytes).map_err(|_| Unreadable::Unknown)?;
    let reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut decoder = reader.into_decoder().map_err(|error| match error {
        image::ImageError::Unsupported(_) => Unreadable::Unknown,
        image::ImageError::Limits(_) => Unreadable::TooLarge,
        _ => Unreadable::Damaged,
    })?;
    let orientation = decoder.orientation().ok();
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|_| Unreadable::Damaged)?;
    if let Some(orientation) = orientation {
        picture.apply_orientation(orientation);
    }
    if picture.width().max(picture.height()) > LONGEST {
        picture = picture.resize(LONGEST, LONGEST, FilterType::CatmullRom);
    }
    let mut out = Cursor::new(Vec::new());
    let written = if is_see_through(&picture) {
        DynamicImage::from(picture.to_rgba8()).write_to(&mut out, ImageFormat::Png)
    } else {
        picture.to_rgb8().write_with_encoder(JpegEncoder::new_with_quality(&mut out, QUALITY))
    };
    written.map_err(|_| Unreadable::Damaged)?;
    Ok(out.into_inner())
}

fn is_see_through(picture: &DynamicImage) -> bool {
    picture.color().has_alpha() && picture.to_rgba8().pixels().any(|pixel| pixel.0[3] < u8::MAX)
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};

    use super::*;

    fn file(width: u32, height: u32, alpha: u8, format: ImageFormat) -> Vec<u8> {
        let image = RgbaImage::from_pixel(width, height, Rgba([200, 40, 40, alpha]));
        let mut out = Cursor::new(Vec::new());
        let image = DynamicImage::from(image);
        let image = if alpha == 255 { image.to_rgb8().into() } else { image };
        image.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    #[test]
    fn reduces_what_is_large_and_keeps_its_shape() {
        let ready = prepare(&file(3200, 800, 255, ImageFormat::Bmp)).unwrap();
        assert_eq!(image::guess_format(&ready).unwrap(), ImageFormat::Jpeg);
        let picture = image::load_from_memory(&ready).unwrap();
        assert_eq!((picture.width(), picture.height()), (1600, 400));
    }

    #[test]
    fn keeps_what_can_be_seen_through() {
        let ready = prepare(&file(20, 10, 90, ImageFormat::Png)).unwrap();
        assert_eq!(image::guess_format(&ready).unwrap(), ImageFormat::Png);
        let picture = image::load_from_memory(&ready).unwrap();
        assert_eq!((picture.width(), picture.height()), (20, 10));
    }

    #[test]
    fn turns_photographs_upright_and_forgets_where_they_were_taken() {
        let plain = file(30, 10, 255, ImageFormat::Jpeg);
        // A tag that says the camera was held on its side.
        let exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        let mut photo = plain[..2].to_vec();
        photo.extend([0xFF, 0xE1]);
        photo.extend((exif.len() as u16 + 2).to_be_bytes());
        photo.extend(exif);
        photo.extend(&plain[2..]);
        let ready = prepare(&photo).unwrap();
        let picture = image::load_from_memory(&ready).unwrap();
        assert_eq!((picture.width(), picture.height()), (10, 30));
        assert!(!ready.windows(4).any(|bytes| bytes == b"Exif"));
    }

    #[test]
    fn says_what_is_wrong() {
        let whole = file(200, 200, 255, ImageFormat::Png);
        assert_eq!(prepare(&whole[..60]), Err(Unreadable::Damaged));
        assert_eq!(prepare(b"\x00\x01\x02\x03"), Err(Unreadable::Unknown));
    }
}
