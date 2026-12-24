use std::sync::Arc;

use gpui::{
    Bounds, BoxShadow, Corners, Hsla, Pixels, Point, RenderImage, Size, Window, fill, hsla, point,
    px, quad, size,
};

use super::{
    board::{LIP, RIM},
    shape::Column,
};

/// How far the spine sticks out on the left of a closed book, in page units.
pub(super) const SPINE: f32 = 6.0;

fn shadow(alpha: f32) -> Hsla {
    hsla(0.0, 0.0, 0.0, alpha)
}

/// Shadows of a book lying on the table: a soft one far below, and one close to its edges.
pub(super) fn table_shadows(unit: Pixels) -> [BoxShadow; 2] {
    [
        BoxShadow {
            color: shadow(0.42),
            offset: point(px(0.0), unit * 26.0),
            blur_radius: unit * 54.0,
            spread_radius: unit * -10.0,
            inset: false,
        },
        BoxShadow {
            color: shadow(0.38),
            offset: point(px(0.0), unit * 5.0),
            blur_radius: unit * 12.0,
            spread_radius: px(0.0),
            inset: false,
        },
    ]
}

/// Draws a page lying flat.
pub fn paint_page(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    image: Option<&Arc<RenderImage>>,
    paper: Hsla,
) {
    match image {
        Some(image) => {
            let image = image.clone();
            // Only fails when the graphics device is lost, which GPUI recovers from.
            let _ = window.paint_image(bounds, bounds, Corners::default(), image, 0, false);
        }
        None => window.paint_quad(fill(bounds, paper)),
    }
}

/// Draws one side of a sheet, over everything drawn before.
pub(super) fn paint_columns(
    window: &mut Window,
    origin: Point<Pixels>,
    page: Size<Pixels>,
    columns: &[Column],
    image: Option<&Arc<RenderImage>>,
    paper: Hsla,
    radius: f32,
) {
    window.paint_layer(|window| {
        for column in columns {
            paint_column(window, origin, page, column, image, paper, radius);
        }
    });
    // Images of a layer hide its rectangles, so the shade needs a layer of its own.
    window.paint_layer(|window| {
        for column in columns.iter().filter(|column| column.shade > 0.001) {
            let bounds = rounded(column_bounds(origin, page, column), page, column, radius);
            window.paint_quad(fill(bounds, shadow(column.shade)));
        }
    });
}

fn column_bounds(origin: Point<Pixels>, page: Size<Pixels>, column: &Column) -> Bounds<Pixels> {
    let height = page.height * column.scale;
    let width = page.width * (column.right - column.left);
    Bounds {
        origin: point(origin.x + page.width * column.left, origin.y - (height - page.height) / 2.0),
        size: size(width, height),
    }
}

/// Shortens a column that is part of a round corner, on the right. `radius` is in page widths.
fn rounded(
    bounds: Bounds<Pixels>,
    page: Size<Pixels>,
    column: &Column,
    radius: f32,
) -> Bounds<Pixels> {
    let into = radius - (1.0 - (column.from + column.to) / 2.0);
    if into <= 0.0 {
        return bounds;
    }
    let cut = page.width * (radius - (radius * radius - into * into).max(0.0).sqrt());
    Bounds {
        origin: point(bounds.origin.x, bounds.origin.y + cut),
        size: size(bounds.size.width, bounds.size.height - cut * 2.0),
    }
}

fn paint_column(
    window: &mut Window,
    origin: Point<Pixels>,
    page: Size<Pixels>,
    column: &Column,
    image: Option<&Arc<RenderImage>>,
    paper: Hsla,
    radius: f32,
) {
    let bounds = column_bounds(origin, page, column);
    let seen = rounded(bounds, page, column, radius);
    let shown = column.to - column.from;
    match image {
        Some(image) if shown > 1e-5 => {
            // The whole page at the size where this slice of it is as wide as the column.
            let full = bounds.size.width / shown;
            let whole = Bounds {
                origin: point(bounds.origin.x - full * column.from, bounds.origin.y),
                size: size(full, bounds.size.height),
            };
            let image = image.clone();
            let _ = window.paint_image(seen, whole, Corners::default(), image, 0, false);
        }
        _ => window.paint_quad(fill(seen, paper)),
    }
}

/// The parts of a book that are neither pages nor boards: its spine, the edges of its sheets,
/// and its shadow on the table.
#[derive(Debug, Clone, Copy)]
pub struct OpenBook {
    /// Top of the fold.
    pub spine: Point<Pixels>,
    pub page: Size<Pixels>,
    pub cloth: Hsla,
    pub paper: Hsla,
    /// How many sheets lie on each side, from 0 to 1.
    pub left: f32,
    pub right: f32,
    /// How far the cover is open, from 0 to 1.
    pub open: f32,
    /// How far the cover lies above its place, on the pages.
    pub raised: Pixels,
    /// Whether it lies on the table. In the air, its shadow is drawn apart.
    pub grounded: bool,
}

impl OpenBook {
    /// Goes under the boards.
    pub fn paint_under(&self, window: &mut Window) {
        let page = self.page;
        let unit = page.width / 480.0;
        let (rim, lip) = (page.width * RIM, page.width * LIP);
        // The shadow of the cover reaches the table as the cover comes down on it.
        let landed = ((self.open - 0.5) * 2.0).clamp(0.0, 1.0);
        let landed = landed * landed * (3.0 - 2.0 * landed);
        let back = unit * SPINE;
        let before = back + (page.width + rim - back) * landed;
        let top = self.spine.y - rim - self.raised;
        let bottom = self.spine.y + page.height + rim + lip;
        let ground = Bounds {
            origin: point(self.spine.x - before, top),
            size: size(before + page.width + rim, bottom - top),
        };
        if self.grounded {
            window.paint_drop_shadows(ground, Corners::all(unit * 7.0), &table_shadows(unit));
        }
        // The spine, seen on the left of a closed book. The open cover hides it.
        let radii =
            Corners { top_left: unit * SPINE, bottom_left: unit * SPINE, ..Corners::all(px(0.0)) };
        let bounds = Bounds {
            origin: point(self.spine.x - back, top),
            size: size(back + unit * 4.0, bottom - top),
        };
        let round = |light: f32| Hsla { l: self.cloth.l * light, ..self.cloth };
        window.paint_quad(quad(bounds, radii, round(0.72), px(0.0), shadow(0.0), <_>::default()));
        let lit = Bounds {
            origin: point(self.spine.x - back * 0.6, bounds.origin.y + unit),
            size: size(back * 0.6, bounds.size.height - unit * 3.0),
        };
        window.paint_quad(fill(lit, round(0.94)));
    }

    /// Goes over the boards and under the pages.
    pub fn paint_sheets(&self, window: &mut Window) {
        let unit = self.page.width / 480.0;
        self.edges(window, 1.0, 1 + (self.right.clamp(0.0, 1.0) * 5.0).round() as usize, unit);
        self.edges(window, -1.0, (self.left.clamp(0.0, 1.0) * 6.0).round() as usize, unit);
    }

    /// What is seen of the pages under a closed cover. Goes over the pages.
    pub fn paint_block(&self, window: &mut Window) {
        let resting = 1.0 - (self.open * 8.0).min(1.0);
        if resting <= 0.0 {
            return;
        }
        let page = self.page;
        let unit = page.width / 480.0;
        let bottom = self.spine.y + page.height;
        for index in 0..8 {
            let line = Bounds {
                origin: point(self.spine.x, bottom - unit * 1.3 * index as f32),
                size: size(page.width, unit * 0.55),
            };
            window.paint_quad(fill(line, shadow(0.16 * resting)));
        }
        // There is hardly any light between the cover and the board below.
        let rim = page.width * RIM;
        let cover = Bounds {
            origin: point(self.spine.x, self.spine.y - rim - self.raised),
            size: size(page.width + rim, page.height + rim * 2.0 + page.width * LIP),
        };
        let dark = BoxShadow {
            color: shadow(0.62 * resting),
            offset: point(px(0.0), unit * 1.5),
            blur_radius: unit * 6.0,
            spread_radius: px(0.0),
            inset: false,
        };
        window.paint_drop_shadows(cover, Corners::all(unit * 8.0), &[dark]);
    }

    /// Sheets below the open pages, showing past their edge.
    fn edges(&self, window: &mut Window, side: f32, sheets: usize, unit: Pixels) {
        // Darkening cream makes it look golden, so it is muted too.
        let tone =
            |light: f32| Hsla { s: self.paper.s * 0.4, l: self.paper.l * light, ..self.paper };
        for index in (1..=sheets).rev() {
            let shift = unit * 1.25 * index as f32;
            let darker = tone(0.93 - 0.03 * (index % 2) as f32);
            let x = if side > 0.0 { self.spine.x } else { self.spine.x - self.page.width - shift };
            let bounds = Bounds {
                origin: point(x, self.spine.y + unit * 0.6 * index as f32),
                size: size(self.page.width + shift, self.page.height),
            };
            let line = tone(0.74);
            window.paint_quad(quad(bounds, unit * 1.5, darker, px(0.5), line, Default::default()));
        }
    }
}
