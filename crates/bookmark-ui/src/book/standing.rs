//! A closed book, from its place on the shelf to its place in the reader.

use std::sync::Arc;

use gpui::{
    Bounds, BoxShadow, Corners, Hsla, Pixels, RenderImage, Window, fill, hsla, point, px, size,
};

use super::{
    board::{LIP, RADIUS},
    paint::{SPINE, paint_columns, table_shadows},
    shape::{Face, closed_book},
};
use crate::motion::{ease_in_out, mix};

const THICKNESS: f32 = 0.17;
/// The book faces the reader from here on, well before it arrives.
pub const FACING: f32 = 0.42;

/// Where a book stands on the shelf.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShelfPlace {
    pub bounds: Bounds<Pixels>,
    /// How much it is turned towards the reader, from 0 to 1.
    pub lift: f32,
}

/// A closed book somewhere on the screen, with its shadow.
#[derive(Debug, Clone)]
pub struct Standing {
    /// Its cover, if it faced the reader.
    pub cover: Bounds<Pixels>,
    /// Angle that shows its spine, in radians.
    yaw: f32,
    ground: Bounds<Pixels>,
    shadows: [BoxShadow; 2],
}

impl Standing {
    pub fn on_shelf(place: &ShelfPlace) -> Self {
        let ShelfPlace { bounds, lift } = *place;
        let unit = bounds.size.width / 480.0;
        let zoom = 0.90 + 0.05 * lift;
        let page = size(bounds.size.width * zoom, bounds.size.height * zoom);
        let top = bounds.center().y - page.height / 2.0 - unit * 14.0 * lift;
        let cover = Bounds { origin: point(bounds.center().x - page.width / 2.0, top), size: page };
        let yaw = 0.46 - 0.30 * lift;
        let columns = closed_book(yaw, THICKNESS, 0.01);
        let left = columns.first().map_or(-0.5, |column| column.left);
        let right = columns.last().map_or(0.5, |column| column.right);
        let ground = Bounds {
            origin: point(bounds.center().x + page.width * left, top + unit * 12.0),
            size: size(page.width * (right - left), page.height - unit * 14.0),
        };
        let shadows = [
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.45),
                offset: point(unit * 10.0, unit * (22.0 + 22.0 * lift)),
                blur_radius: unit * (38.0 + 34.0 * lift),
                spread_radius: unit * -4.0,
                inset: false,
            },
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.35),
                offset: point(unit * 2.0, unit * 6.0),
                blur_radius: unit * 10.0,
                spread_radius: px(0.0),
                inset: false,
            },
        ];
        Self { cover, yaw, ground, shadows }
    }

    /// Lying closed in the reader. `raised` is how far `cover` lies above the back board.
    pub fn in_reader(cover: Bounds<Pixels>, page: Pixels, raised: Pixels) -> Self {
        let unit = page / 480.0;
        let back = unit * SPINE;
        let ground = Bounds {
            origin: point(cover.origin.x - back, cover.origin.y),
            size: size(cover.size.width + back, cover.size.height + raised + page * LIP),
        };
        Self { cover, yaw: 0.0, ground, shadows: table_shadows(unit) }
    }

    /// Between this place, at 0, and another, at 1.
    pub fn towards(&self, other: &Self, t: f32) -> Self {
        let turned = ease_in_out(t / FACING);
        let shadow = |index: usize| {
            let (a, b) = (&self.shadows[index], &other.shadows[index]);
            BoxShadow {
                color: Hsla { a: mix(a.color.a, b.color.a, t), ..a.color },
                offset: point(
                    between(a.offset.x, b.offset.x, t),
                    between(a.offset.y, b.offset.y, t),
                ),
                blur_radius: between(a.blur_radius, b.blur_radius, t),
                spread_radius: between(a.spread_radius, b.spread_radius, t),
                inset: false,
            }
        };
        Self {
            cover: between_bounds(self.cover, other.cover, t),
            yaw: mix(self.yaw, other.yaw, turned),
            ground: between_bounds(self.ground, other.ground, t),
            shadows: [shadow(0), shadow(1)],
        }
    }

    pub fn paint_shadow(&self, window: &mut Window) {
        let radius = self.cover.size.width / 480.0 * 7.0;
        window.paint_drop_shadows(self.ground, Corners::all(radius), &self.shadows);
    }

    pub fn paint(&self, window: &mut Window, image: Option<&Arc<RenderImage>>, cloth: Hsla) {
        let page = self.cover.size;
        // Columns of one device pixel, on the grid of the screen.
        let factor = window.scale_factor();
        let center = px((f32::from(self.cover.center().x) * factor).round() / factor);
        let origin = point(center, self.cover.origin.y);
        let width = 1.0 / (f32::from(page.width) * factor).max(1.0);
        let columns = closed_book(self.yaw, THICKNESS, width);
        for side in columns.chunk_by(|a, b| a.face == b.face) {
            let front = side[0].face == Face::Front;
            let radius = if front { RADIUS } else { 0.0 };
            paint_columns(window, origin, page, side, image.filter(|_| front), cloth, radius);
        }
        window.paint_layer(|window| {
            for column in columns.iter().filter(|column| column.face == Face::Back) {
                // Raised bands across the spine.
                let height = page.height * column.scale;
                let top = origin.y - (height - page.height) / 2.0;
                let (light, dark) = (hsla(0.0, 0.0, 1.0, 0.16), hsla(0.0, 0.0, 0.0, 0.25));
                for (at, thickness, color) in [
                    (0.16, 0.008, light),
                    (0.168, 0.006, dark),
                    (0.80, 0.008, light),
                    (0.808, 0.006, dark),
                ] {
                    let band = Bounds {
                        origin: point(origin.x + page.width * column.left, top + height * at),
                        size: size(page.width * (column.right - column.left), height * thickness),
                    };
                    window.paint_quad(fill(band, color));
                }
            }
        });
    }
}

fn between(a: Pixels, b: Pixels, t: f32) -> Pixels {
    a + (b - a) * t
}

fn between_bounds(a: Bounds<Pixels>, b: Bounds<Pixels>, t: f32) -> Bounds<Pixels> {
    Bounds {
        origin: point(between(a.origin.x, b.origin.x, t), between(a.origin.y, b.origin.y, t)),
        size: size(
            between(a.size.width, b.size.width, t),
            between(a.size.height, b.size.height, t),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_book_leaves_the_shelf_as_it_stood_and_arrives_facing_the_reader() {
        let bounds =
            Bounds { origin: point(px(60.0), px(170.0)), size: size(px(168.0), px(241.5)) };
        let shelf = Standing::on_shelf(&ShelfPlace { bounds, lift: 1.0 });
        let cover = Bounds { origin: point(px(320.0), px(60.0)), size: size(px(580.0), px(840.0)) };
        let reader = Standing::in_reader(cover, px(570.0), px(18.0));
        let start = shelf.towards(&reader, 0.0);
        assert_eq!((start.cover, start.yaw, start.ground), (shelf.cover, shelf.yaw, shelf.ground));
        assert_eq!(start.shadows, shelf.shadows);
        let end = shelf.towards(&reader, 1.0);
        assert!((f32::from(end.cover.size.width) - 580.0).abs() < 0.01);
        assert_eq!(end.yaw, 0.0);
        // It grows all along, and never leaves the way between the two.
        let widths: Vec<_> = (0..=20)
            .map(|step| shelf.towards(&reader, step as f32 / 20.0).cover.size.width)
            .collect();
        assert!(widths.windows(2).all(|pair| pair[0] < pair[1]));
    }
}
