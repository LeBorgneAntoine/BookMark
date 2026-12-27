//! The way of a book between the shelf and the reader.
//!
//! The book never leaves the screen: it is drawn above both views while one takes the place
//! of the other. Small and at an angle, it is drawn like on the shelf. Large, it is drawn by
//! the reader itself, so that nothing changes when it arrives. On the way, one melts into
//! the other.

use std::time::Instant;

use bookmark_core::{book::BookSummary, id::BookId};
use bookmark_ui::{
    book::{FACING, ShelfPlace, Standing},
    motion::{Glide, ease_in_out},
};
use gpui::{
    AnyElement, App, Entity, IntoElement as _, ParentElement as _, Styled as _, Window, canvas, div,
};

use crate::{
    book::BookView,
    covers::{Seen, cloth, covers},
    library::LibraryView,
};

const HASTE: f32 = 12.5;
/// The cover starts to open here, while the book still settles.
const OPENS: f32 = 0.965;
/// An open book does not go further back than this before it is closed.
const SHUT: f32 = 0.7;
/// Close enough to either end for nobody to see the difference.
const ARRIVED: f32 = 0.0012;
/// Longest wait for the shelf to show where the book goes, in seconds.
const PATIENCE: f32 = 0.4;

pub struct Passage {
    summary: BookSummary,
    book: Entity<BookView>,
    /// Towards the reader, or back to the shelf.
    opening: bool,
    /// 0 on the shelf, 1 in the reader.
    way: Glide,
    /// Where it comes from. The way back leads to wherever the book stands by then.
    from: Option<ShelfPlace>,
    opened: bool,
    waited: f32,
    ticked: Option<Instant>,
}

impl Passage {
    pub fn to_reader(
        summary: BookSummary,
        book: Entity<BookView>,
        from: ShelfPlace,
        cx: &mut App,
    ) -> Self {
        book.update(cx, |book, cx| book.arrive(cx));
        Self {
            summary,
            book,
            opening: true,
            way: Glide::new(0.0, HASTE),
            from: Some(from),
            opened: false,
            waited: 0.0,
            ticked: None,
        }
    }

    pub fn to_shelf(summary: BookSummary, book: Entity<BookView>, cx: &mut App) -> Self {
        book.update(cx, |book, cx| book.depart(cx));
        Self {
            summary,
            book,
            opening: false,
            way: Glide::new(1.0, HASTE),
            from: None,
            opened: true,
            waited: 0.0,
            ticked: None,
        }
    }

    pub fn id(&self) -> &BookId {
        &self.summary.id
    }

    pub fn book(&self) -> &Entity<BookView> {
        &self.book
    }

    pub fn is_opening(&self) -> bool {
        self.opening
    }

    /// Changes its mind on the way, without a jump.
    pub fn turn_back(&mut self, cx: &mut App) {
        self.opening = !self.opening;
        let opening = self.opening;
        self.opened = !opening;
        self.waited = 0.0;
        self.book.update(cx, |book, cx| if opening { book.arrive(cx) } else { book.depart(cx) });
    }

    /// Moves the book. Returns whether it is still on its way.
    pub fn advance(&mut self, library: &Entity<LibraryView>, cx: &mut App) -> bool {
        let now = Instant::now();
        // The first frame of a view takes longer: the book must not jump over it.
        let seconds =
            self.ticked.map_or(0.0, |ticked| (now - ticked).as_secs_f32()).min(1.0 / 30.0);
        self.ticked = Some(now);
        if self.from(library, cx).is_none()
            || self.book.read(cx).stage().read(cx).standing().is_none()
        {
            self.waited += seconds;
            return self.waited < PATIENCE;
        }
        let to = match self.opening {
            true => 1.0,
            false if self.book.read(cx).stage().read(cx).is_shut() => 0.0,
            false => SHUT,
        };
        self.way.advance(to, seconds);
        if self.opening && !self.opened && self.way.at > OPENS {
            self.opened = true;
            self.book.update(cx, |book, cx| book.open(cx));
        }
        if self.opening { self.way.at < 1.0 - ARRIVED } else { self.way.at > ARRIVED }
    }

    /// Leaves the book where it was going.
    pub fn finish(self, cx: &mut App) {
        let (opening, opened) = (self.opening, self.opened);
        self.book.update(cx, |book, cx| {
            if opening && !opened {
                book.open(cx);
            }
            book.stage().clone().update(cx, |stage, cx| stage.settle(cx));
        });
    }

    /// How much is seen of the view it goes to.
    pub fn unveiled(&self) -> f32 {
        let way = if self.opening { self.way.at } else { 1.0 - self.way.at };
        ease_in_out(way / 0.7)
    }

    fn from(&self, library: &Entity<LibraryView>, cx: &App) -> Option<ShelfPlace> {
        self.from.or_else(|| library.read(cx).place(self.id()))
    }

    /// The book, to be drawn above everything.
    pub fn render(
        &self,
        library: &Entity<LibraryView>,
        window: &Window,
        cx: &mut App,
    ) -> AnyElement {
        let way = self.way.at;
        // The reader's book appears under the other, which then fades away. All of it happens
        // while the book is shut and faces the reader, when both look alike.
        let reader = ease_in_out((way - FACING * 0.7) / (FACING * 0.3));
        let shelf = 1.0 - ease_in_out((way - FACING) / (SHUT - FACING - 0.02));
        let from = self.from.map(Ok).unwrap_or_else(|| Err(library.clone()));
        let id = self.id().clone();
        let stage = self.book.read(cx).stage().clone();
        // A text that scrolls covers the book, or lets it go.
        let uncovered = stage.read(cx).uncovered();
        let place = {
            let stage = stage.clone();
            // Known only once both views are laid out.
            move |cx: &App| {
                let from = match &from {
                    Ok(place) => Some(*place),
                    Err(library) => library.read(cx).place(&id),
                };
                let reader = stage.read(cx).standing()?;
                // While the shelf is not there yet, the book waits in the reader.
                Some(match from {
                    Some(from) => Standing::on_shelf(&from).towards(&reader, way),
                    None => reader,
                })
            }
        };
        let cover = covers(cx).update(cx, |covers, cx| {
            let pixels = (185.0 * window.scale_factor()).ceil() as u32;
            let small = covers.get(&self.summary, Seen::OnShelf, pixels, cx);
            let large = covers.large(&self.summary.id);
            if way > 0.2 { large.or(small) } else { small.or(large) }
        });
        let cloth = cloth(self.summary.cover.palette);
        let layer = || div().absolute().inset_0().size_full();
        let (shadow, body) = (place.clone(), place.clone());
        div()
            .absolute()
            .inset_0()
            .size_full()
            .opacity(uncovered)
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, (), window, cx| {
                        if let Some(standing) = shadow(cx) {
                            standing.paint_shadow(window);
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .children((reader > 0.0).then(|| {
                layer().opacity(reader).child(
                    canvas(
                        |_, _, _| (),
                        move |_, (), window, cx| {
                            if let Some(standing) = body(cx) {
                                stage.update(cx, |stage, cx| {
                                    stage.paint_travelling(window, standing.cover, cx);
                                });
                            }
                        },
                    )
                    .size_full(),
                )
            }))
            .children((shelf > 0.0).then(|| {
                layer().opacity(shelf).child(
                    canvas(
                        |_, _, _| (),
                        move |_, (), window, cx| {
                            if let Some(standing) = place(cx) {
                                standing.paint(window, cover.as_ref(), cloth);
                            }
                        },
                    )
                    .size_full(),
                )
            }))
            .into_any_element()
    }
}
