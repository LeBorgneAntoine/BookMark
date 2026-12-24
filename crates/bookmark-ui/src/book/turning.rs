//! A sheet in flight, from its movement to the screen.

use std::sync::Arc;

use gpui::{
    App, Bounds, Corners, Hsla, ImageId, Pixels, Point, RenderImage, Rgba, Window, point, size,
};
use image::{Frame, RgbaImage};

use super::{
    board::{self, Bgr, Face, LIP, RADIUS, RIM, THICKNESS},
    flight::Flight,
    raster::{Leaf, Picture, Slab, draw},
    sheet::Pose,
};

/// Above this many pixels, a moving sheet is drawn a little smaller and enlarged. Nobody
/// sees it while it moves, and everybody sees a movement that stutters.
const MOST_PIXELS: f32 = 2_600_000.0;

/// What is printed on one side of a sheet.
#[derive(Clone)]
pub enum Print {
    Image(Arc<RenderImage>),
    Blank(Hsla),
    /// The outside of a cover, in plain cloth without an image.
    Cover(Option<Arc<RenderImage>>),
    /// The inside of a cover: cloth around an endpaper.
    Lining(Option<Arc<RenderImage>>, Hsla),
    /// The board under the pages.
    Under,
}

#[derive(Clone, Copy, PartialEq)]
enum PrintKey {
    Image(ImageId),
    Blank(Hsla),
    Cover(Option<ImageId>),
    Lining(Option<ImageId>, Hsla),
    Under,
}

impl Print {
    fn key(&self) -> PrintKey {
        match self {
            Self::Image(image) => PrintKey::Image(image.id),
            Self::Blank(color) => PrintKey::Blank(*color),
            Self::Cover(image) => PrintKey::Cover(image.as_ref().map(|image| image.id)),
            Self::Lining(image, paper) => {
                PrintKey::Lining(image.as_ref().map(|image| image.id), *paper)
            }
            Self::Under => PrintKey::Under,
        }
    }

    fn picture(&self, place: &Place) -> Picture {
        let cloth = place.cloth.map_or([0.0; 3], bgr);
        let (mut sheet, face) = match self {
            Self::Image(image) => return Picture::new(image.clone()),
            Self::Blank(color) => {
                let [b, g, r] = bgr(*color).map(|value| value.round() as u8);
                return Picture::plain(b, g, r);
            }
            Self::Cover(image) => (image.as_deref().and_then(copy), Face::Outside),
            Self::Lining(image, paper) => {
                let mut sheet = match image.as_deref().and_then(copy) {
                    // As large as its endpaper asks, so that none of its pixels is lost.
                    Some(paper) => {
                        let page = (paper.width as f32, paper.height as f32);
                        let mut sheet = board::blank(page, cloth);
                        board::line(&mut sheet, &paper.pixels, paper.width);
                        sheet
                    }
                    None => {
                        let mut sheet = board::blank(place.page, cloth);
                        let [b, g, r] = bgr(*paper).map(|value| value.round() as u8);
                        let (width, height) = (place.page.0 as usize, place.page.1 as usize);
                        board::line(&mut sheet, &vec![[b, g, r, 255]; width * height], width);
                        sheet
                    }
                };
                board::finish(&mut sheet, Face::Inside);
                return Picture::made(sheet.width, sheet.pixels);
            }
            Self::Under => (None, Face::Under),
        };
        let mut sheet = sheet.take().unwrap_or_else(|| board::blank(place.page, cloth));
        board::finish(&mut sheet, face);
        Picture::made(sheet.width, sheet.pixels)
    }
}

fn bgr(color: Hsla) -> Bgr {
    let color = Rgba::from(color);
    [color.b, color.g, color.r].map(|value| value * 255.0)
}

/// The pixels of an image, to be changed.
fn copy(image: &RenderImage) -> Option<board::Sheet> {
    let size = image.size(0);
    let (width, height) =
        (usize::try_from(size.width.0).ok()?, usize::try_from(size.height.0).ok()?);
    let pixels = image.as_bytes(0)?.as_chunks::<4>().0;
    (width > 0 && pixels.len() == width * height).then(|| board::Sheet {
        width,
        height,
        pixels: pixels.to_vec(),
    })
}

/// Where a sheet turns. Sizes are in device pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// Top of the fold.
    pub spine: Point<Pixels>,
    /// Size of a device pixel.
    pub pixel: Pixels,
    /// Size of the pages.
    pub page: (f32, f32),
    /// The cloth of a board. A sheet of paper has none.
    pub cloth: Option<Hsla>,
    /// How far it is moved up, for what lies on a pile.
    pub raised: f32,
    /// Enlarges or reduces the picture on the screen, without drawing it again.
    pub zoom: f32,
}

impl Place {
    /// Boards are larger than the pages.
    fn sheet(&self) -> (f32, f32) {
        let rim = self.rim();
        (self.page.0 + rim, self.page.1 + rim * 2.0)
    }

    fn rim(&self) -> f32 {
        if self.cloth.is_some() { self.page.0 * RIM } else { 0.0 }
    }
}

struct Side {
    key: PrintKey,
    cloth: Option<Hsla>,
    picture: Picture,
}

/// The last picture of the sheet, kept for as long as it does not move.
struct Drawn {
    pose: Pose,
    prints: (PrintKey, PrintKey),
    place: Place,
    image: Arc<RenderImage>,
    /// Corner and size, in device pixels from the top of the fold.
    corner: (f32, f32),
    size: (f32, f32),
}

pub struct TurningSheet {
    pub flight: Flight,
    front: Option<Side>,
    back: Option<Side>,
    drawn: Option<Drawn>,
}

impl TurningSheet {
    pub fn new(flight: Flight) -> Self {
        Self { flight, front: None, back: None, drawn: None }
    }

    /// Draws the sheet and its shadow over the pages.
    pub fn paint(&mut self, window: &mut Window, place: &Place, front: &Print, back: &Print) {
        let pose = self.flight.pose();
        let prints = (front.key(), back.key());
        let same = self.drawn.as_ref().is_some_and(|drawn| {
            // Moving the book is no reason to draw it again.
            let place = Place { spine: drawn.place.spine, zoom: drawn.place.zoom, ..*place };
            drawn.pose == pose && drawn.prints == prints && drawn.place == place
        });
        if !same {
            let front = side(&mut self.front, front, place);
            let back = side(&mut self.back, back, place);
            let (width, height) = place.sheet();
            let scale = (MOST_PIXELS / (width * height)).sqrt().min(1.0);
            let scaled = |(width, height): (f32, f32)| (width * scale, height * scale);
            let leaf = Leaf {
                pose,
                front,
                back,
                size: scaled(place.sheet()),
                rise: (place.rim() + place.raised) * scale,
                page: scaled(place.page),
                slab: place.cloth.map(|cloth| {
                    let unit = place.page.0 * scale;
                    Slab {
                        cloth: bgr(cloth),
                        radius: RADIUS * unit,
                        thickness: THICKNESS * unit,
                        lip: LIP * unit,
                    }
                }),
            };
            let Some(drawing) = draw(&leaf) else { return };
            let size = (drawing.width as f32 / scale, drawing.height as f32 / scale);
            let corner = (drawing.left as f32 / scale, drawing.top as f32 / scale);
            let Some(image) = RgbaImage::from_raw(drawing.width, drawing.height, drawing.pixels)
            else {
                return;
            };
            let image = Arc::new(RenderImage::new(vec![Frame::new(image)]));
            let drawn = Drawn { pose, prints, place: *place, image, corner, size };
            if let Some(old) = self.drawn.replace(drawn) {
                // Only fails when the graphics device is lost, which GPUI recovers from.
                let _ = window.drop_image(old.image);
            }
        }
        let Some(drawn) = &self.drawn else { return };
        let pixel = place.pixel * place.zoom;
        let bounds = Bounds {
            origin: point(
                place.spine.x + pixel * drawn.corner.0,
                place.spine.y + pixel * drawn.corner.1,
            ),
            size: size(pixel * drawn.size.0, pixel * drawn.size.1),
        };
        let image = drawn.image.clone();
        window.paint_layer(|window| {
            let _ = window.paint_image(bounds, bounds, Corners::default(), image, 0, false);
        });
    }

    /// Gives back the memory of the graphics card.
    pub fn discard(&mut self, cx: &mut App) {
        if let Some(drawn) = self.drawn.take() {
            cx.drop_image(drawn.image, None);
        }
    }
}

/// Prepares a side the first time, and again when a page was drawn anew meanwhile.
fn side<'a>(side: &'a mut Option<Side>, print: &Print, place: &Place) -> &'a Picture {
    let key = print.key();
    if side.as_ref().is_some_and(|side| side.key != key || side.cloth != place.cloth) {
        *side = None;
    }
    &side
        .get_or_insert_with(|| Side { key, cloth: place.cloth, picture: print.picture(place) })
        .picture
}
