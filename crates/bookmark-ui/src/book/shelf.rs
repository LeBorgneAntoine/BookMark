use std::sync::Arc;

use gpui::{
    AnimationExt as _, App, Bounds, BoxShadow, Corners, ElementId, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, RenderImage, RenderOnce, SpringAnimation, Styled as _,
    Window, canvas, div, fill, hsla, point, px, size,
};

use super::{
    paint::paint_columns,
    shape::{Face, closed_book},
};
use crate::motion;

const THICKNESS: f32 = 0.17;

/// A closed book. It turns towards the reader when `lifted`.
#[derive(IntoElement)]
pub struct ShelfBook {
    id: ElementId,
    cover: Option<Arc<RenderImage>>,
    cloth: Hsla,
    width: Pixels,
    lifted: bool,
}

impl ShelfBook {
    pub fn new(id: impl Into<ElementId>, width: Pixels, cloth: Hsla) -> Self {
        Self { id: id.into(), cover: None, cloth, width, lifted: false }
    }

    pub fn cover(mut self, cover: Option<Arc<RenderImage>>) -> Self {
        self.cover = cover;
        self
    }

    pub fn lifted(mut self, lifted: bool) -> Self {
        self.lifted = lifted;
        self
    }
}

impl RenderOnce for ShelfBook {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let height = self.width * (690.0 / 480.0);
        let Self { id, cover, cloth, width, lifted } = self;
        let spring = SpringAnimation::new(motion::LIVELY).to(if lifted { 1.0 } else { 0.0 });
        div().id(id.clone()).w(width).h(height).child(div().size_full().with_spring(
            (id, "turn"),
            spring,
            move |this, lift: f32| {
                this.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            paint(window, bounds, cover.as_ref(), cloth, lift);
                        },
                    )
                    .size_full(),
                )
            },
        ))
    }
}

fn paint(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    cover: Option<&Arc<RenderImage>>,
    cloth: Hsla,
    lift: f32,
) {
    let unit = bounds.size.width / 480.0;
    let zoom = 0.90 + 0.05 * lift;
    let page = size(bounds.size.width * zoom, bounds.size.height * zoom);
    let rise = unit * 14.0 * lift;
    // Columns of one device pixel, on the grid of the screen.
    let factor = window.scale_factor();
    let center = px((f32::from(bounds.center().x) * factor).round() / factor);
    let origin = point(center, bounds.center().y - page.height / 2.0 - rise);
    let width = 1.0 / (f32::from(page.width) * factor).max(1.0);
    let columns = closed_book(0.46 - 0.30 * lift, THICKNESS, width);
    let left = columns.first().map_or(-0.5, |column| column.left);
    let right = columns.last().map_or(0.5, |column| column.right);
    let ground = Bounds {
        origin: point(origin.x + page.width * left, origin.y + unit * 12.0),
        size: size(page.width * (right - left), page.height - unit * 14.0),
    };
    let dark = |alpha| hsla(0.0, 0.0, 0.0, alpha);
    window.paint_drop_shadows(
        ground,
        Corners::all(unit * 6.0),
        &[
            BoxShadow {
                color: dark(0.45),
                offset: point(unit * 10.0, unit * (22.0 + 22.0 * lift)),
                blur_radius: unit * (38.0 + 34.0 * lift),
                spread_radius: unit * -4.0,
                inset: false,
            },
            BoxShadow {
                color: dark(0.35),
                offset: point(unit * 2.0, unit * 6.0),
                blur_radius: unit * 10.0,
                spread_radius: px(0.0),
                inset: false,
            },
        ],
    );
    for side in columns.chunk_by(|a, b| a.face == b.face) {
        let image = cover.filter(|_| side[0].face == Face::Front);
        paint_columns(window, origin, page, side, image, cloth);
    }
    window.paint_layer(|window| {
        for column in columns.iter().filter(|column| column.face == Face::Back) {
            // Raised bands across the spine.
            let height = page.height * column.scale;
            let top = origin.y - (height - page.height) / 2.0;
            for (at, thickness, color) in [
                (0.16, 0.008, hsla(0.0, 0.0, 1.0, 0.16)),
                (0.168, 0.006, dark(0.25)),
                (0.80, 0.008, hsla(0.0, 0.0, 1.0, 0.16)),
                (0.808, 0.006, dark(0.25)),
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
