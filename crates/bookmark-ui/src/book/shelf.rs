use std::{cell::Cell, rc::Rc, sync::Arc};

use gpui::{
    AnimationExt as _, App, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderImage, RenderOnce, SpringAnimation, Styled as _, Window,
    canvas, div,
};

use super::standing::{ShelfPlace, Standing};
use crate::motion;

/// A closed book. It turns towards the reader when `lifted`.
#[derive(IntoElement)]
pub struct ShelfBook {
    id: ElementId,
    cover: Option<Arc<RenderImage>>,
    cloth: Hsla,
    width: Pixels,
    lifted: bool,
    place: Option<Rc<Cell<Option<ShelfPlace>>>>,
    away: bool,
}

impl ShelfBook {
    pub fn new(id: impl Into<ElementId>, width: Pixels, cloth: Hsla) -> Self {
        Self { id: id.into(), cover: None, cloth, width, lifted: false, place: None, away: false }
    }

    pub fn cover(mut self, cover: Option<Arc<RenderImage>>) -> Self {
        self.cover = cover;
        self
    }

    pub fn lifted(mut self, lifted: bool) -> Self {
        self.lifted = lifted;
        self
    }

    /// Says where the book stands, every time it is drawn.
    pub fn track(mut self, place: Rc<Cell<Option<ShelfPlace>>>) -> Self {
        self.place = Some(place);
        self
    }

    /// Leaves its place empty.
    pub fn away(mut self, away: bool) -> Self {
        self.away = away;
        self
    }
}

impl RenderOnce for ShelfBook {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let height = self.width * (690.0 / 480.0);
        let Self { id, cover, cloth, width, lifted, place, away } = self;
        let spring = SpringAnimation::new(motion::LIVELY).to(if lifted { 1.0 } else { 0.0 });
        div().id(id.clone()).w(width).h(height).child(div().size_full().with_spring(
            (id, "turn"),
            spring,
            move |this, lift: f32| {
                let place = place.clone();
                this.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            let at = ShelfPlace { bounds, lift };
                            if let Some(place) = place {
                                place.set(Some(at));
                            }
                            if !away {
                                let standing = Standing::on_shelf(&at);
                                standing.paint_shadow(window);
                                standing.paint(window, cover.as_ref(), cloth);
                            }
                        },
                    )
                    .size_full(),
                )
            },
        ))
    }
}
