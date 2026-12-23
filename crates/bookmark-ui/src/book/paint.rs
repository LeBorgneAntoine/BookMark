use std::sync::Arc;

use gpui::{
    Bounds, BoxShadow, Corners, Hsla, Pixels, Point, RenderImage, Size, Window, fill, hsla,
    linear_color_stop, linear_gradient, point, px, quad, size,
};

use super::shape::{self, Column, Face};

fn shadow(alpha: f32) -> Hsla {
    hsla(0.0, 0.0, 0.0, alpha)
}

/// Images of the two sides of a leaf. A missing one is drawn as blank paper.
#[derive(Clone)]
pub struct Faces {
    pub front: Option<Arc<RenderImage>>,
    pub back: Option<Arc<RenderImage>>,
    pub paper: Hsla,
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

/// Draws a leaf. `spine` is the top of the fold and `page` the size of a page.
pub fn paint_leaf(
    window: &mut Window,
    spine: Point<Pixels>,
    page: Size<Pixels>,
    columns: &[Column],
    faces: &Faces,
) {
    for side in columns.chunk_by(|a, b| a.face == b.face) {
        let image = match side[0].face {
            Face::Front => faces.front.as_ref(),
            Face::Back => faces.back.as_ref(),
        };
        paint_columns(window, spine, page, side, image, faces.paper);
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
) {
    window.paint_layer(|window| {
        for column in columns {
            paint_column(window, origin, page, column, image, paper);
        }
    });
    // Images of a layer hide its rectangles, so the shade needs a layer of its own.
    window.paint_layer(|window| {
        for column in columns.iter().filter(|column| column.shade > 0.004) {
            let bounds = column_bounds(origin, page, column);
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

fn paint_column(
    window: &mut Window,
    origin: Point<Pixels>,
    page: Size<Pixels>,
    column: &Column,
    image: Option<&Arc<RenderImage>>,
    paper: Hsla,
) {
    let bounds = column_bounds(origin, page, column);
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
            let _ = window.paint_image(bounds, whole, Corners::default(), image, 0, false);
        }
        _ => window.paint_quad(fill(bounds, paper)),
    }
}

/// Darkens the pages under a turning leaf.
pub fn leaf_shadows(
    window: &mut Window,
    spine: Point<Pixels>,
    page: Size<Pixels>,
    columns: &[Column],
    progress: f32,
) {
    let height = (progress * std::f32::consts::PI).sin();
    let strength = 0.34 * height;
    if strength < 0.01 {
        return;
    }
    let (left, right) = shape::extent(columns);
    let reach = 0.06 + 0.22 * height;
    if right > 0.0 && right < 1.0 {
        let width = reach.min(1.0 - right);
        let bounds = Bounds {
            origin: point(spine.x + page.width * right, spine.y),
            size: size(page.width * width, page.height),
        };
        window.paint_quad(fill(bounds, fade(90.0, strength)));
    }
    if left < 0.0 && left > -1.0 {
        let width = reach.min(1.0 + left);
        let bounds = Bounds {
            origin: point(spine.x + page.width * (left - width), spine.y),
            size: size(page.width * width, page.height),
        };
        window.paint_quad(fill(bounds, fade(270.0, strength)));
    }
}

fn fade(angle: f32, strength: f32) -> gpui::Background {
    linear_gradient(
        angle,
        linear_color_stop(shadow(strength), 0.0),
        linear_color_stop(shadow(0.0), 1.0),
    )
}

/// The parts of an open book that do not turn: boards, page edges and shadows.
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
    /// Whether the left board is open.
    pub left_board: bool,
}

impl OpenBook {
    pub fn paint_under(&self, window: &mut Window) {
        let page = self.page;
        let unit = page.width / 480.0;
        let overhang = unit * 9.0;
        // Closed on the left, the board stops just behind the fold.
        let before = if self.left_board { page.width + overhang } else { unit * 4.0 };
        let board = Bounds {
            origin: point(self.spine.x - before, self.spine.y - overhang),
            size: size(before + page.width + overhang, page.height + overhang * 2.0),
        };
        let radii = Corners::all(unit * 7.0);
        window.paint_drop_shadows(
            board,
            radii,
            &[
                BoxShadow {
                    color: shadow(0.42),
                    offset: point(px(0.0), unit * 26.0),
                    blur_radius: unit * 54.0,
                    spread_radius: unit * -10.0,
                    inset: false,
                },
                BoxShadow {
                    color: shadow(0.35),
                    offset: point(px(0.0), unit * 5.0),
                    blur_radius: unit * 12.0,
                    spread_radius: px(0.0),
                    inset: false,
                },
            ],
        );
        let light = Hsla { l: (self.cloth.l + 0.10).min(1.0), ..self.cloth };
        window.paint_quad(quad(board, radii, self.cloth, px(1.0), light, Default::default()));
        self.edges(window, 1.0, self.right, unit);
        if self.left_board {
            self.edges(window, -1.0, self.left, unit);
        }
    }

    /// Sheets below the open pages, showing past their edge.
    fn edges(&self, window: &mut Window, side: f32, amount: f32, unit: Pixels) {
        let sheets = 1 + (amount.clamp(0.0, 1.0) * 5.0).round() as usize;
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

    /// The fold, and light falling on the pages. Drawn over the flat pages.
    pub fn paint_fold(&self, window: &mut Window) {
        let height = self.page.height;
        let mut band = |from: f32, to: f32, angle: f32, strength: f32| {
            let bounds = Bounds {
                origin: point(self.spine.x + self.page.width * from, self.spine.y),
                size: size(self.page.width * (to - from), height),
            };
            window.paint_quad(fill(bounds, fade(angle, strength)));
        };
        band(0.0, 0.12, 90.0, 0.20);
        band(0.0, 0.025, 90.0, 0.22);
        if self.left_board {
            band(-0.10, 0.0, 270.0, 0.16);
            band(-0.02, 0.0, 270.0, 0.20);
        }
    }
}
