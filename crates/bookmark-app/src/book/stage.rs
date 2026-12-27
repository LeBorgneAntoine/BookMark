//! The open book: draws it and turns its pages. In edit mode, selects and edits its text.

mod change;
mod full;
mod scroll;
mod veil;

use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use bookmark_core::{
    book::BookSummary,
    id::ChapterId,
    settings::{PageTurn, Reader, TurnSpeed},
};
use bookmark_typeset::{
    Block, Color, Format, PAGE_HEIGHT, PAGE_WIDTH, PageLook, PageStyle, Place, Rect, Side,
};
use bookmark_ui::{
    ActiveTokens as _, IconName,
    book::{
        Flight, Material, OpenBook, Place as Site, Print, RIM, Standing, TurningSheet, paint_page,
    },
    motion::{Pace, ease_in_out, ease_out},
};
use gpui::{
    AnimationExt as _, AnyElement, AppContext as _, Bounds, Context, CursorStyle, Entity,
    EventEmitter, FocusHandle, Hsla, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point,
    Render, RenderImage, Rgba, ScrollDelta, ScrollEvent, Size, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, actions, canvas, div, fill, point,
    prelude::FluentBuilder as _, px, size,
};
use gpui_component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, Textarea, TextareaState},
};

use self::{change::Change, scroll::Scroll, veil::Veil};
use super::{
    closing::Choice,
    editing::{self, Spot, Wanted, follow},
    layout::{BookLayout, CLOSED, Composer, Kind, spread_of},
};
use crate::{
    covers::{Seen, cloth, covers},
    fonts::family,
    preferences::{change, page_look, settings},
    press::texture,
    services::services,
    session::Place as Reached,
    tr,
};

actions!(
    stage,
    [
        NextPage,
        PreviousPage,
        FirstPage,
        LastPage,
        LineDown,
        LineUp,
        LargerText,
        SmallerText,
        StopEditing
    ]
);

pub const KEY_CONTEXT: &str = "Stage";
/// Space the text area keeps around its text.
const EDITOR_PADDING: Size<Pixels> = Size { width: px(12.0), height: px(8.0) };
const WHEEL_REST: Duration = Duration::from_millis(220);
/// A sheet waits this long for the pictures of its pages before it starts to turn.
const PATIENCE: Duration = Duration::from_millis(180);
/// Sheets in the air at once. Beyond, the earlier ones land.
const MOST_SHEETS: usize = 6;
/// Between two sheets in the air, in turns.
const APART: f32 = 0.02;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassageAction {
    Rewrite,
    Expand,
    Shorten,
    Illustrate,
    Ask,
}

/// How the text is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Book,
    /// In one column.
    Scroll,
    /// On pages that fill the window.
    Full,
}

fn view_of(style: &PageStyle) -> View {
    match style.format {
        Format::Page => View::Book,
        Format::Scroll { .. } => View::Scroll,
        Format::Sheet { .. } => View::Full,
    }
}

pub enum StageEvent {
    /// Another spread is open, or about to be.
    Moved,
    SelectionChanged,
    /// Edit mode was turned on or off.
    ModeChanged,
    /// There is more or less room for the text.
    Resized,
    Act(PassageAction),
    /// Something offered by the closing page.
    Chosen(Choice),
    Edited {
        chapter: ChapterId,
        source: Arc<str>,
        range: Range<usize>,
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Selection {
    pub chapter: usize,
    pub range: Range<usize>,
}

/// A passage shown to the author, wherever it is once the pages are laid out.
struct Mark {
    chapter: ChapterId,
    text: String,
    found: Option<Selection>,
}

impl Mark {
    fn find(&mut self, layout: &BookLayout) {
        self.found = layout.index_of(&self.chapter).and_then(|chapter| {
            let start = layout.chapters[chapter].source.find(&self.text)?;
            Some(Selection { chapter, range: start..start + self.text.len() })
        });
    }
}

struct Texture {
    face: super::layout::Face,
    look: PageLook,
    width: u32,
    image: Arc<RenderImage>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Geometry {
    /// The whole stage.
    area: Bounds<Pixels>,
    page: Size<Pixels>,
    /// Top of the pages.
    top: Pixels,
    center: Pixels,
    /// Pixels per page unit.
    unit: Pixels,
    /// Page width in device pixels.
    width: u32,
}

impl Geometry {
    /// Size of a device pixel.
    fn pixel(&self) -> Pixels {
        self.page.width / self.width as f32
    }
}

/// A sheet between spread `low` and spread `high`. It lies on the right when `low` is open.
struct Turn {
    low: i32,
    high: i32,
    sheet: TurningSheet,
    asked: Instant,
    started: bool,
}

enum Gesture {
    None,
    /// Pressed on a page: a click or the start of a drag.
    Pressed {
        at: Point<Pixels>,
        forward: bool,
    },
    Dragging,
    /// Pressed on the text in edit mode. A click that goes nowhere edits the paragraph.
    Selecting {
        at: Point<Pixels>,
        /// `None` on a page without a word.
        anchor: Option<usize>,
    },
    /// The scroll bar, held this far below its top.
    Thumb {
        held: f32,
    },
}

struct Editing {
    chapter: usize,
    page: usize,
    area: Rect,
    range: Range<usize>,
    source: Arc<str>,
    input: Entity<TextareaState>,
    _events: Subscription,
}

struct Hit {
    page: usize,
    /// In page units, from the corner of the text area.
    x: f32,
    y: f32,
    inside: bool,
}

pub struct Stage {
    focus: FocusHandle,
    summary: BookSummary,
    composer: Arc<Mutex<Composer>>,
    layout: Arc<BookLayout>,
    /// The spread that is open, or will be once every sheet has landed.
    spread: i32,
    /// Sheets in the air, from left to right.
    turns: Vec<Turn>,
    /// The cover while it does not turn, on either side, and the board under the pages.
    cover: TurningSheet,
    under: TurningSheet,
    ticked: Option<Instant>,
    textures: HashMap<usize, Texture>,
    drawing: bool,
    geometry: Option<Geometry>,
    /// Device pixels per pixel of the interface.
    factor: f32,
    gesture: Gesture,
    selection: Option<Selection>,
    mark: Option<Mark>,
    editing: Option<Editing>,
    wanted: Option<Wanted>,
    /// Off, the pages can only be turned, wherever they are held.
    edit_mode: bool,
    /// Whether the pointer is over text that can be edited.
    over_text: bool,
    locked: bool,
    /// Whether the pages are being laid out again.
    outdated: bool,
    /// Between the shelf and the reader, the window draws the book above both.
    travelling: bool,
    /// The book closes in a hurry, to go back to the shelf.
    folding: bool,
    wheel: f32,
    turned_at: Option<Instant>,
    flat_turn: bool,
    veil: Veil,
    scroll: Scroll,
    change: Change,
    pace: Pace,
    /// Whether nothing else is left in the window.
    whole: bool,
    _covers: Subscription,
}

impl EventEmitter<StageEvent> for Stage {}

impl Stage {
    pub fn new(
        summary: BookSummary,
        composer: Arc<Mutex<Composer>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let covers = cx.observe(&covers(cx), |_, _, cx| cx.notify());
        cx.on_release(|this, cx| {
            this.cover.discard(cx);
            this.under.discard(cx);
            this.turns.iter_mut().for_each(|turn| turn.sheet.discard(cx));
            for (_, texture) in this.textures.drain() {
                cx.drop_image(texture.image, None);
            }
            for image in this.change.take_images() {
                cx.drop_image(image, None);
            }
        })
        .detach();
        Self {
            focus: cx.focus_handle(),
            summary,
            composer,
            layout: Arc::default(),
            spread: CLOSED,
            turns: Vec::new(),
            cover: TurningSheet::new(Flight::landed(Material::Board, false)),
            under: TurningSheet::new(Flight::landed(Material::Board, false)),
            ticked: None,
            textures: HashMap::new(),
            drawing: false,
            geometry: None,
            factor: 1.0,
            gesture: Gesture::None,
            selection: None,
            mark: None,
            editing: None,
            wanted: None,
            edit_mode: false,
            over_text: false,
            locked: false,
            outdated: false,
            travelling: false,
            folding: false,
            wheel: 0.0,
            turned_at: None,
            flat_turn: false,
            veil: Veil::default(),
            scroll: Scroll::default(),
            change: Change::default(),
            pace: Pace::default(),
            whole: false,
            _covers: covers,
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    pub fn layout(&self) -> &Arc<BookLayout> {
        &self.layout
    }

    pub fn set_summary(&mut self, summary: BookSummary, cx: &mut Context<Self>) {
        self.summary = summary;
        cx.notify();
    }

    /// While locked, the text can be read but not changed.
    pub fn set_locked(&mut self, locked: bool, cx: &mut Context<Self>) {
        self.locked = locked;
        if locked {
            (self.editing, self.wanted) = (None, None);
        }
        cx.notify();
    }

    pub fn is_edit_mode(&self) -> bool {
        self.edit_mode
    }

    /// Chooses what the mouse does on the text: edit it, or turn the page like anywhere else.
    pub fn set_edit_mode(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.edit_mode == on {
            return;
        }
        self.commit_edit(cx);
        self.clear_selection(cx);
        (self.edit_mode, self.over_text, self.wanted) = (on, false, None);
        cx.emit(StageEvent::ModeChanged);
        cx.notify();
    }

    /// Tells that the pages are being laid out again, or that they are up to date.
    pub fn set_outdated(&mut self, outdated: bool, cx: &mut Context<Self>) {
        self.outdated = outdated;
        cx.notify();
    }

    pub fn set_layout(&mut self, layout: Arc<BookLayout>, cx: &mut Context<Self>) {
        let reached = self.place();
        let (before, view) = (self.view(), view_of(&layout.style));
        let (scrolled, scrolls) = (before == View::Scroll, view == View::Scroll);
        let restyled = self.layout.style != layout.style;
        let kept = self.change.kept.take().filter(|_| !scrolled);
        let reached = kept.filter(|kept| self.spread_at(kept) == self.spread).unwrap_or(reached);
        // A paragraph being written is where the author is.
        let reached = self.edited_place().unwrap_or(reached);
        let place = self.layout.follow(self.spread, &layout);
        let open = if self.is_veiled() { self.veil.open } else { self.spread != CLOSED };
        // A text that is written grows downwards. One that changes its size does it around
        // the line being read.
        let spot = match scrolled && scrolls {
            true if restyled => self.held_spot(),
            true => self.spot_at(0.0),
            false => None,
        };
        let in_book = before == View::Book && view == View::Book;
        if open {
            self.change.kept = Some(reached.clone());
        }
        let changes = open && restyled && !in_book && !self.travelling;
        if changes {
            self.keep_past(cx);
        } else if restyled {
            // Neither the pages nor what is held on them are the same.
            self.land_all(cx);
            self.forget_past(cx);
            if !in_book {
                self.forget_images(cx);
            }
        }
        self.layout = layout;
        let place = if scrolls {
            CLOSED
        } else if open && restyled {
            self.spread_at(&reached)
        } else {
            place
        };
        let moved = place != self.spread;
        self.spread = self.clamp(place);
        if view != before {
            self.cover_book(false, true);
        }
        if scrolls {
            self.set_strips(spot);
        }
        if view != before && view != View::Book && open {
            match view {
                View::Scroll => self.open_scroll(&reached, cx),
                _ => self.open_full(&reached, cx),
            }
            self.cover_book(true, true);
            self.veil.covers_book = false;
        } else if scrolls {
            // The column has moved with its words.
        } else if moved {
            // Sheets in the air know the pages by their old numbers.
            self.land_all(cx);
            cx.emit(StageEvent::Moved);
        } else if self.turns.last().is_some_and(|turn| turn.high > self.layout.last_spread()) {
            self.land_all(cx);
        }
        self.place_editor();
        let stale = self.selection.as_ref().is_some_and(|selection| {
            self.layout
                .chapters
                .get(selection.chapter)
                .is_none_or(|chapter| chapter.source.get(selection.range.clone()).is_none())
        });
        if stale {
            self.clear_selection(cx);
        }
        if let Some(mark) = &mut self.mark {
            mark.find(&self.layout);
        }
        self.draw_pages(cx);
        cx.notify();
    }

    // ---- From and to the shelf -------------------------------------------------------

    /// The book is about to come from the shelf, closed.
    pub fn arrive(&mut self, cx: &mut Context<Self>) {
        self.leave(cx);
        self.land_all(cx);
        self.forget_past(cx);
        (self.travelling, self.folding, self.spread) = (true, false, CLOSED);
        self.cover_book(false, true);
        cx.notify();
    }

    /// The book goes back to the shelf. It closes on the way, and the author's place in it
    /// does not change.
    pub fn depart(&mut self, cx: &mut Context<Self>) {
        self.leave(cx);
        self.forget_past(cx);
        (self.travelling, self.folding) = (true, true);
        self.cover_book(false, false);
        if self.spread != CLOSED && !self.is_veiled() {
            let closing = self.turns.first().is_some_and(|turn| turn.low == CLOSED);
            if closing && self.turns.len() == 1 {
                self.turns[0].sheet.flight.send(false);
            } else {
                self.land_all(cx);
                self.lift(CLOSED, self.spread, false);
            }
            self.spread = CLOSED;
            self.gesture = Gesture::None;
            self.draw_pages(cx);
        }
        cx.notify();
    }

    /// The book is in the reader.
    pub fn settle(&mut self, cx: &mut Context<Self>) {
        (self.travelling, self.folding) = (false, false);
        cx.notify();
    }

    pub fn is_shut(&self) -> bool {
        self.is_veiled() || (self.spread == CLOSED && self.turns.is_empty())
    }

    /// The closed book in the reader, whether it is there yet or not.
    pub fn standing(&self) -> Option<Standing> {
        let geometry = self.geometry?;
        let raised = self.pile(&geometry);
        Some(Standing::in_reader(self.closed_cover(&geometry), geometry.page.width, raised))
    }

    /// How far a closed cover lies above its board. A book gets thicker as it is written.
    fn pile(&self, geometry: &Geometry) -> Pixels {
        geometry.unit * (14.0 + 5.0 * self.thickness())
    }

    fn thickness(&self) -> f32 {
        (0.3 + self.layout.last_spread().max(1) as f32 / 40.0).min(1.0)
    }

    fn closed_cover(&self, geometry: &Geometry) -> Bounds<Pixels> {
        let page = geometry.page;
        let rim = page.width * RIM;
        let pixel = geometry.pixel();
        let left = pixel * ((geometry.center - page.width * 0.5) / pixel).round();
        Bounds {
            origin: point(left, geometry.top - rim - self.pile(geometry)),
            size: size(page.width + rim, page.height + rim * 2.0),
        }
    }

    /// Draws the book on its way, so that its closed cover fills `cover`. Its shadow is
    /// left out.
    pub fn paint_travelling(
        &mut self,
        window: &mut Window,
        cover: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let (image, look) = self.looks(cx);
        self.paint(window, image, look, Some(cover));
    }

    /// The image of the cover and the colours of the pages.
    fn looks(&self, cx: &mut Context<Self>) -> (Option<Arc<RenderImage>>, PageLook) {
        let width = self.geometry.map_or(960, |geometry| geometry.width).min(1400);
        let summary = &self.summary;
        let cover =
            covers(cx).update(cx, |covers, cx| covers.get(summary, Seen::InReader, width, cx));
        (cover, page_look(&settings(cx).book))
    }

    fn view(&self) -> View {
        view_of(&self.layout.style)
    }

    /// Room for the text.
    pub fn room(&self) -> Option<Size<Pixels>> {
        self.geometry.map(|geometry| geometry.area.size)
    }

    /// Tells that the pages have the window for themselves, or that they share it.
    pub fn set_whole(&mut self, whole: bool, cx: &mut Context<Self>) {
        self.whole = whole;
        cx.notify();
    }

    /// Pages that fill the window have no cover to go back to.
    fn clamp(&self, spread: i32) -> i32 {
        let first = if self.view() == View::Full && self.veil.open { 0 } else { CLOSED };
        self.layout.clamp(spread).max(first)
    }

    /// The spread that is open, or will be once the page has turned.
    fn spread(&self) -> i32 {
        self.spread
    }

    // ---- Where the reader is ---------------------------------------------------------

    /// Where the pages are, to tell whether the reader moved them.
    pub fn position(&self) -> i32 {
        if self.is_scrolling() { self.scroll_position() } else { self.spread }
    }

    pub fn place(&self) -> Reached {
        if self.is_scrolling() {
            return self.scrolled_place();
        }
        let Ok(spread) = usize::try_from(self.spread) else { return Reached::Page(self.spread) };
        match self.layout.words_on([2 * spread, 2 * spread + 1]) {
            Some((chapter, at)) => {
                Reached::Text { chapter: self.layout.chapters[chapter].id.clone(), at }
            }
            None if self.layout.chapter_at(self.spread).is_some() => Reached::End,
            None => Reached::Page(self.spread),
        }
    }

    fn spread_at(&self, place: &Reached) -> i32 {
        match place {
            Reached::Page(spread) => *spread,
            Reached::End => self.layout.last_spread(),
            Reached::Text { chapter, at } => {
                let index = self.layout.index_of(chapter);
                let page = index.and_then(|index| self.layout.page_showing(index, *at));
                page.map_or(0, spread_of)
            }
        }
    }

    /// Opens the book where the reader left it.
    pub fn open_at(&mut self, place: &Reached, cx: &mut Context<Self>) {
        match self.view() {
            View::Book => self.go(self.spread_at(place).max(0), cx),
            View::Scroll => self.open_scroll(place, cx),
            View::Full => self.open_full(place, cx),
        }
    }

    pub fn go_to_page(&mut self, page: usize, cx: &mut Context<Self>) {
        if self.is_scrolling() {
            self.scroll_to_page(page, cx);
        } else {
            self.go(spread_of(page), cx);
        }
    }

    /// Goes to the end of a chapter, where it is being written.
    pub fn go_to_end(&mut self, chapter: usize, cx: &mut Context<Self>) {
        if self.is_scrolling() {
            self.scroll_to_end(chapter, cx);
        } else if let Some(page) = self.layout.last_page(chapter)
            && spread_of(page) != self.spread
        {
            self.go(spread_of(page), cx);
        }
    }

    /// The chapter being read.
    pub fn chapter(&self) -> Option<usize> {
        if self.is_scrolling() {
            self.scrolled_chapter()
        } else {
            self.layout.chapter_at(self.spread)
        }
    }

    /// Whether the reader has not reached the first chapter yet.
    pub fn is_before_text(&self) -> bool {
        if self.is_scrolling() {
            return self.is_above_text();
        }
        self.layout.first_page(0).is_some_and(|page| self.spread < spread_of(page))
    }

    /// Pages between what is on screen and the end of a chapter.
    pub fn pages_after(&self, chapter: usize) -> usize {
        if self.is_scrolling() {
            self.left_to_read(chapter)
        } else {
            self.layout.pages_after(self.spread, chapter)
        }
    }

    /// Pages on screen, or parts of the column.
    fn open_pages(&self) -> Vec<usize> {
        if self.is_scrolling() {
            return self.visible_strips();
        }
        let left = usize::try_from(self.spread).map(|spread| 2 * spread);
        left.map(|left| vec![left, left + 1]).unwrap_or_default()
    }

    /// The parts of the chapters that are on screen.
    pub fn text_on_screen(&self) -> Vec<(usize, Range<usize>)> {
        if self.is_scrolling() {
            return self.strips_on_screen();
        }
        let faces = self.open_pages().into_iter().filter_map(|page| self.layout.faces.get(page));
        let text = |face: &super::layout::Face| {
            let Kind::Chapter(chapter) = face.kind else { return None };
            Some((chapter, face.page.as_ref()?.text()?))
        };
        faces.filter_map(text).collect()
    }

    /// Settings changed: pages may need another colour or size.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.draw_pages(cx);
        cx.notify();
    }

    // ---- Selection -------------------------------------------------------------------

    pub fn selection(&self) -> Option<&Selection> {
        self.selection.as_ref()
    }

    pub fn selected_text(&self) -> Option<&str> {
        let selection = self.selection.as_ref()?;
        self.layout.chapters.get(selection.chapter)?.source.get(selection.range.clone())
    }

    /// The selection with the paragraphs around it, when its words appear more than once.
    pub fn surroundings(&self) -> Option<String> {
        let selection = self.selection.as_ref()?;
        let chapter = self.layout.chapters.get(selection.chapter)?;
        let text = self.selected_text()?.trim();
        if text.is_empty() || chapter.source.matches(text).nth(1).is_none() {
            return None;
        }
        let touches = |block: &&Block| {
            block.source.start < selection.range.end && block.source.end > selection.range.start
        };
        let first = chapter.blocks.iter().position(|block| touches(&block))?;
        let last = chapter.blocks.iter().rposition(|block| touches(&block))?;
        let start = chapter.blocks[first.saturating_sub(1)].source.start;
        let end = chapter.blocks[(last + 1).min(chapter.blocks.len() - 1)].source.end;
        chapter.source.get(start..end).map(str::to_owned)
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        if self.selection.take().is_some() {
            cx.emit(StageEvent::SelectionChanged);
            cx.notify();
        }
    }

    /// Shows a passage of a chapter on the pages, or no passage any more.
    pub fn set_mark(&mut self, passage: Option<(ChapterId, String)>, cx: &mut Context<Self>) {
        self.mark = passage.map(|(chapter, text)| Mark { chapter, text, found: None });
        if let Some(mark) = &mut self.mark {
            mark.find(&self.layout);
        }
        cx.notify();
    }

    /// Turns to the marked passage.
    pub fn go_to_mark(&mut self, cx: &mut Context<Self>) {
        let Some(found) = self.mark.as_ref().and_then(|mark| mark.found.as_ref()) else { return };
        let page = self.layout.faces.iter().position(|face| {
            face.kind == Kind::Chapter(found.chapter)
                && face.page.as_ref().is_some_and(|page| !page.areas(&found.range).is_empty())
        });
        let Some(page) = page else { return };
        if self.is_scrolling() {
            let area = self.layout.faces[page].page.as_ref().map(|page| page.areas(&found.range));
            let y = area.and_then(|areas| Some(areas.first()?.y)).unwrap_or_default();
            self.scroll_to_line(page, y, cx);
        } else {
            self.go(spread_of(page), cx);
        }
    }

    // ---- Turning pages ---------------------------------------------------------------

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.is_scrolling() {
            self.stride(forward, cx);
            return;
        }
        let target = self.spread() + if forward { 1 } else { -1 };
        self.go(target, cx);
    }

    /// Opens a spread, turning a single sheet however far it is.
    fn go(&mut self, target: i32, cx: &mut Context<Self>) {
        if self.view() == View::Full && !self.veil.open {
            self.lay_full(target, cx);
            return;
        }
        let target = self.clamp(target);
        if target == self.spread {
            cx.notify();
            return;
        }
        self.leave(cx);
        let (from, forward) = (self.spread, target > self.spread);
        let (low, high) = (from.min(target), from.max(target));
        let book = &settings(cx).book;
        if book.page_turn == PageTurn::Instant || cx.reduce_motion() || self.geometry.is_none() {
            self.land_all(cx);
        } else if let Some(turn) = self.turns.iter_mut().find(|turn| {
            (turn.low, turn.high) == (low, high) && turn.sheet.flight.leftwards() != forward
        }) {
            // It is still in the air: it only has to come back.
            turn.sheet.flight.send(forward);
        } else {
            let crosses = self.turns.iter().any(|turn| turn.low < high && turn.high > low);
            if crosses || self.turns.len() >= MOST_SHEETS || self.held().is_some() {
                self.land_all(cx);
            }
            self.lift(low, high, forward);
        }
        self.spread = target;
        self.turned_at = Some(Instant::now());
        self.draw_pages(cx);
        cx.emit(StageEvent::Moved);
        cx.notify();
    }

    /// Takes a sheet from the book, to be turned.
    fn lift(&mut self, low: i32, high: i32, forward: bool) -> &mut Turn {
        let material = match low {
            CLOSED => Material::Board,
            _ if self.flat_turn => Material::Card,
            _ => Material::Paper,
        };
        // As good as chance, and the same page always turns the same way.
        let habit = (low as f32 * 2.4).sin();
        let turn = Turn {
            low,
            high,
            sheet: TurningSheet::new(Flight::turning(material, forward, habit)),
            asked: Instant::now(),
            started: false,
        };
        let at = self.turns.partition_point(|turn| turn.low < low);
        self.turns.insert(at, turn);
        &mut self.turns[at]
    }

    fn held(&mut self) -> Option<&mut Turn> {
        self.turns.iter_mut().find(|turn| turn.sheet.flight.is_held())
    }

    /// Lays every sheet down at once.
    fn land_all(&mut self, cx: &mut Context<Self>) {
        for mut turn in self.turns.drain(..) {
            turn.sheet.discard(cx);
        }
        if matches!(self.gesture, Gesture::Dragging) {
            self.gesture = Gesture::None;
        }
    }

    /// Moves the sheets that are in the air. Returns whether they need another frame.
    fn tick(&mut self, cx: &mut Context<Self>) -> bool {
        let now = Instant::now();
        // After a pause, go on from where it was rather than jump.
        let seconds =
            self.ticked.map_or(0.0, |ticked| (now - ticked).as_secs_f32()).min(1.0 / 20.0);
        if self.turns.is_empty() {
            self.ticked = None;
            return false;
        }
        self.ticked = Some(now);
        let pace = match settings(cx).book.turn_speed {
            TurnSpeed::Fast => 1.5,
            TurnSpeed::Normal => 1.0,
            TurnSpeed::Slow => 0.65,
        };
        // Someone who turns many pages is in a hurry.
        let pace = pace * (1.0 + 0.3 * (self.turns.len() - 1) as f32);
        let pace = if self.folding { 2.6 } else { pace };
        let ready = |turn: &Turn, textures: &HashMap<usize, Texture>| {
            sides(turn.low, turn.high)
                .into_iter()
                .flatten()
                .all(|page| textures.contains_key(&page))
        };
        for turn in &mut self.turns {
            if !turn.started {
                turn.started = ready(turn, &self.textures) || turn.asked.elapsed() > PATIENCE;
                continue;
            }
            let held = turn.sheet.flight.is_held();
            turn.sheet.flight.advance(if held { seconds } else { seconds * pace });
        }
        // Sheets push each other, they never cross.
        for at in 1..self.turns.len() {
            let before = self.turns[at - 1].sheet.flight.pose().progress;
            let flight = &mut self.turns[at].sheet.flight;
            if flight.leftwards() {
                flight.confine(0.0, (before - APART).max(0.0));
            }
        }
        for at in (1..self.turns.len()).rev() {
            let after = self.turns[at].sheet.flight.pose().progress;
            let flight = &mut self.turns[at - 1].sheet.flight;
            if !flight.leftwards() {
                flight.confine((after + APART).min(1.0), 1.0);
            }
        }
        let count = self.turns.len();
        while let Some(turn) = self.turns.first()
            && turn.sheet.flight.has_landed()
            && turn.sheet.flight.leftwards()
        {
            self.turns.remove(0).sheet.discard(cx);
        }
        while let Some(turn) = self.turns.last()
            && turn.sheet.flight.has_landed()
            && let Some(mut turn) = self.turns.pop()
        {
            turn.sheet.discard(cx);
        }
        if self.turns.len() != count {
            self.draw_pages(cx);
        }
        if self.turns.is_empty() {
            self.ticked = None;
        }
        self.turns.iter().any(|turn| !turn.started || !turn.sheet.flight.is_still())
    }

    /// Forgets what belongs to the pages about to be left.
    fn leave(&mut self, cx: &mut Context<Self>) {
        self.commit_edit(cx);
        self.clear_selection(cx);
    }

    /// Takes a sheet between the fingers: the one that is falling, or a new one.
    fn drag(&mut self, forward: bool, x: f32, y: f32, cx: &mut Context<Self>) {
        let spread = self.spread;
        let falling = self.turns.iter().position(|turn| {
            let forward = turn.sheet.flight.leftwards();
            spread == if forward { turn.high } else { turn.low }
        });
        let turn = match falling {
            Some(at) => &mut self.turns[at],
            None => {
                let (low, high) = if forward { (spread, spread + 1) } else { (spread - 1, spread) };
                if self.clamp(low) != low || self.clamp(high) != high {
                    return;
                }
                self.leave(cx);
                self.lift(low, high, forward)
            }
        };
        turn.sheet.flight.grab(x, y);
        self.gesture = Gesture::Dragging;
        self.draw_pages(cx);
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        let Some(turn) = self.held() else { return };
        turn.sheet.flight.release();
        self.spread = if turn.sheet.flight.leftwards() { turn.high } else { turn.low };
        if cx.reduce_motion() {
            self.land_all(cx);
        }
        self.draw_pages(cx);
        cx.emit(StageEvent::Moved);
        cx.notify();
    }

    // ---- Page images -----------------------------------------------------------------

    /// Pages needed now or soon, most urgent first.
    fn wanted(&self) -> Vec<usize> {
        if self.is_scrolling() {
            return self.wanted_strips();
        }
        let mut spreads = Vec::with_capacity(8);
        for turn in &self.turns {
            spreads.extend([turn.high, turn.low]);
        }
        let spread = self.spread();
        spreads.extend([spread, spread + 1, spread - 1]);
        let mut pages: Vec<usize> = Vec::with_capacity(16);
        for page in spreads
            .into_iter()
            .filter_map(|s| usize::try_from(s).ok())
            .flat_map(|s| [2 * s, 2 * s + 1])
        {
            if page < self.layout.faces.len() && !pages.contains(&page) {
                pages.push(page);
            }
        }
        pages
    }

    fn forget_images(&mut self, cx: &mut Context<Self>) {
        for (_, texture) in self.textures.drain() {
            cx.drop_image(texture.image, None);
        }
    }

    /// Width of the images of the pages, in device pixels.
    fn image_width(&self) -> Option<u32> {
        if self.is_scrolling() {
            Some((self.layout.style.sheet_width() * self.factor).round() as u32)
        } else {
            Some(self.pages()?.width)
        }
    }

    /// Draws the next page image that is missing or out of date, then goes on until none is.
    fn draw_pages(&mut self, cx: &mut Context<Self>) {
        if self.drawing || self.awaits_size() {
            return;
        }
        let Some(width) = self.image_width() else { return };
        let look = page_look(&settings(cx).book);
        let wanted = self.wanted();
        let next = wanted.iter().copied().find(|page| {
            self.textures.get(page).is_none_or(|texture| {
                texture.width != width
                    || texture.look != self.look_of(*page, look)
                    || !texture.face.is_same(&self.layout.faces[*page])
            })
        });
        let Some(page) = next else {
            let unused: Vec<_> =
                self.textures.keys().copied().filter(|page| !wanted.contains(page)).collect();
            for page in unused {
                if let Some(texture) = self.textures.remove(&page) {
                    cx.drop_image(texture.image, None);
                }
            }
            return;
        };
        self.drawing = true;
        let look = self.look_of(page, look);
        let face = self.layout.faces[page].clone();
        let layout = self.layout.clone();
        let composer = self.composer.clone();
        let drawn = services(cx).press.run({
            let face = face.clone();
            move |typesetter| {
                let style = &layout.style;
                let scale = width as f32 / style.sheet_width();
                let composer = composer.lock().unwrap_or_else(PoisonError::into_inner);
                let place = Place { number: page, folio: face.folio.as_deref() };
                let content = face.page.as_deref();
                let images = composer.images();
                let image = match content {
                    Some(strip) if style.is_scroll() => {
                        typesetter.render_strip(strip, style, look, scale, images)
                    }
                    _ => typesetter.render(content, style, look, place, scale, images),
                };
                texture(image)
            }
        });
        cx.spawn(async move |this, cx| {
            let image = drawn.await;
            let _ = this.update(cx, |this, cx| {
                this.drawing = false;
                let Some(image) = image else { return };
                let texture = Texture { face, look, width, image };
                if let Some(old) = this.textures.insert(page, texture) {
                    cx.drop_image(old.image, None);
                }
                this.draw_pages(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Colours of a page. The endpaper is tinted like the cloth of the cover.
    fn look_of(&self, page: usize, look: PageLook) -> PageLook {
        match self.layout.faces.get(page).map(|face| face.kind) {
            Some(Kind::Endpaper) => {
                let paper = Rgba::from(endpaper(cloth(self.summary.cover.palette)));
                let channel = |value: f32| (value * 255.0).round() as u8;
                PageLook {
                    paper: Color(channel(paper.r), channel(paper.g), channel(paper.b)),
                    ..look
                }
            }
            _ => look,
        }
    }

    fn image(&self, page: usize) -> Option<&Arc<RenderImage>> {
        self.textures.get(&page).map(|texture| &texture.image)
    }

    // ---- Geometry --------------------------------------------------------------------

    fn measure(&mut self, area: Bounds<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let factor = window.scale_factor();
        let width = (f32::from(area.size.width) - 56.0) / (PAGE_WIDTH * (1.0 + RIM) * 2.0);
        let height = (f32::from(area.size.height) - 44.0) / (PAGE_HEIGHT + PAGE_WIDTH * RIM * 2.0);
        let unit = width.min(height).clamp(0.35, 1.7);
        // Whole device pixels, so page images are never resampled when lying flat.
        let columns = (PAGE_WIDTH * unit * factor).round().max(1.0);
        let unit = columns / factor / PAGE_WIDTH;
        let rows = (PAGE_HEIGHT * unit * factor).round();
        let snap = |value: Pixels| px((f32::from(value) * factor).round() / factor);
        let page = size(px(columns / factor), px(rows / factor));
        let geometry = Geometry {
            area,
            page,
            top: snap(area.center().y - page.height / 2.0),
            center: snap(area.center().x),
            unit: px(unit),
            width: columns as u32,
        };
        self.measure_scroll(area, factor);
        if self.geometry != Some(geometry) || self.factor != factor {
            let room = self.room();
            (self.geometry, self.factor) = (Some(geometry), factor);
            if room != self.room() {
                cx.emit(StageEvent::Resized);
            }
            self.draw_pages(cx);
        }
    }

    /// Where the pages that can be read are.
    fn pages(&self) -> Option<Geometry> {
        let geometry = self.geometry?;
        Some(if self.view() == View::Full { self.full_geometry(geometry) } else { geometry })
    }

    /// The fold. A closed book is centred on its cover.
    ///
    /// Always between two pixels: pages that straddle them would be blurred.
    fn spine(&self, geometry: &Geometry) -> Pixels {
        if self.view() == View::Full && self.spread != CLOSED {
            return geometry.center;
        }
        let open = match self.turns.first() {
            Some(turn) if turn.low == CLOSED => ease_in_out(turn.sheet.flight.pose().progress),
            Some(_) => 1.0,
            None if self.spread == CLOSED => 0.0,
            None => 1.0,
        };
        let spine = geometry.center - geometry.page.width * 0.5 * (1.0 - open);
        let pixel = geometry.pixel();
        pixel * (spine / pixel).round()
    }

    fn hit(&self, position: Point<Pixels>) -> Option<Hit> {
        if self.is_scrolling() {
            return self.hit_strip(position);
        }
        let geometry = self.pages()?;
        let (width, height) = self.layout.style.page_size();
        let spread = usize::try_from(self.spread).ok()?;
        let y = (position.y - geometry.top) / geometry.unit;
        let x = (position.x - geometry.center) / geometry.unit;
        if !(0.0..height).contains(&y) || x.abs() >= width {
            return None;
        }
        let (page, side, x) = if x < 0.0 {
            (2 * spread, Side::Left, x + width)
        } else {
            (2 * spread + 1, Side::Right, x)
        };
        let text = self.layout.style.text_area(side);
        let inside = (text.x - 6.0..text.x + text.width + 6.0).contains(&x)
            && (text.y..text.y + text.height).contains(&y);
        Some(Hit { page, x: x - text.x, y: y - text.y, inside })
    }

    /// Where a rectangle of a page's text is in the window.
    fn on_screen(&self, page: usize, rect: Rect) -> Option<Bounds<Pixels>> {
        let geometry = self.pages()?;
        if self.is_scrolling() {
            let text = self.layout.style.text_area(Side::Left);
            let corner = self.strip_origin(page);
            let unit = px(self.scroll.zoom);
            return Some(Bounds {
                origin: corner + point(unit * (text.x + rect.x), unit * (text.y + rect.y)),
                size: size(unit * rect.width, unit * rect.height),
            });
        }
        let (side, left) = if page.is_multiple_of(2) {
            (Side::Left, geometry.center - geometry.page.width)
        } else {
            (Side::Right, geometry.center)
        };
        let text = self.layout.style.text_area(side);
        Some(Bounds {
            origin: point(
                left + geometry.unit * (text.x + rect.x),
                geometry.top + geometry.unit * (text.y + rect.y),
            ),
            size: size(geometry.unit * rect.width, geometry.unit * rect.height),
        })
    }

    // ---- Pointer ---------------------------------------------------------------------

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Otherwise the focus would come back here after a paragraph editor took it.
        window.prevent_default();
        window.focus(&self.focus, cx);
        let was_editing = self.editing.is_some();
        self.commit_edit(cx);
        self.wanted = None;
        let ready = !self.travelling && (self.veil.open || !self.is_veiled());
        let Some(geometry) = self.pages().filter(|_| ready) else { return };
        if !self.turns.is_empty() {
            // Between two pages, a press can only be for the next one, or to catch this one.
            if self.held().is_none() {
                let forward = event.position.x > self.spine(&geometry);
                self.gesture = Gesture::Pressed { at: event.position, forward };
            }
            return;
        }
        if self.spread == CLOSED && !self.is_scrolling() {
            let cover = Bounds {
                origin: point(geometry.center - geometry.page.width / 2.0, geometry.top),
                size: geometry.page,
            };
            if cover.contains(&event.position) {
                self.gesture = Gesture::Pressed { at: event.position, forward: true };
            }
            return;
        }
        let Some(hit) = self.hit(event.position) else {
            self.clear_selection(cx);
            return;
        };
        let face = self.layout.faces[hit.page].clone();
        match (face.kind, &face.page) {
            (Kind::Chapter(chapter), Some(page)) if hit.inside && self.writable() => {
                self.clear_selection(cx);
                let anchor = page.position_at(hit.x, hit.y);
                self.selection = anchor.map(|anchor| Selection { chapter, range: anchor..anchor });
                self.gesture = Gesture::Selecting { at: event.position, anchor };
            }
            // This click is only for leaving the paragraph.
            _ if was_editing => {}
            _ => {
                self.clear_selection(cx);
                let forward = hit.page % 2 == 1;
                self.gesture = Gesture::Pressed { at: event.position, forward };
            }
        }
        cx.notify();
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            // The button was released where nobody could tell us.
            if matches!(self.gesture, Gesture::Thumb { .. }) {
                self.gesture = Gesture::None;
            }
            if matches!(self.gesture, Gesture::Dragging) {
                self.gesture = Gesture::None;
                self.release(cx);
            }
            let over_text = self.writable()
                && self.turns.is_empty()
                && self.hit(event.position).is_some_and(|hit| {
                    hit.inside && matches!(self.layout.faces[hit.page].kind, Kind::Chapter(_))
                });
            if std::mem::replace(&mut self.over_text, over_text) != over_text {
                cx.notify();
            }
            return;
        }
        let Some(geometry) = self.pages() else { return };
        let x = (event.position.x - self.spine(&geometry)) / geometry.page.width;
        let y = (event.position.y - geometry.top) / geometry.page.height;
        match self.gesture {
            Gesture::Thumb { held } => self.drag_thumb(event.position.y, held, cx),
            Gesture::Pressed { at, forward }
                if !self.is_scrolling() && (event.position.x - at.x).abs() > px(5.0) =>
            {
                self.drag(forward, x, y, cx);
            }
            Gesture::Dragging => {
                let Some(turn) = self.held() else { return };
                turn.sheet.flight.pull(x, y);
            }
            Gesture::Selecting { at, anchor: Some(anchor) } => {
                let Some(selection) = &self.selection else { return };
                // A hand that shakes a little is not selecting.
                let moved = (event.position.x - at.x).abs().max((event.position.y - at.y).abs());
                if selection.range.is_empty() && moved < px(4.0) {
                    return;
                }
                let chapter = selection.chapter;
                let Some(hit) = self.hit(event.position) else { return };
                let face = &self.layout.faces[hit.page];
                if face.kind != Kind::Chapter(chapter) {
                    return;
                }
                let position = face.page.as_ref().and_then(|page| page.position_at(hit.x, hit.y));
                if let Some(position) = position {
                    let range = anchor.min(position)..anchor.max(position);
                    self.selection = Some(Selection { chapter, range });
                }
            }
            _ => return,
        }
        cx.notify();
    }

    /// The page a click on the table of contents leads to.
    fn entry_under(&self, position: Point<Pixels>) -> Option<usize> {
        let hit = self.hit(position).filter(|hit| hit.inside && self.turns.is_empty())?;
        let face = &self.layout.faces[hit.page];
        let page = face.page.as_ref().filter(|_| face.kind == Kind::Contents)?;
        self.layout.first_page(page.entry_at(hit.y)?)
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        match std::mem::replace(&mut self.gesture, Gesture::None) {
            Gesture::Pressed { at, forward } => match self.entry_under(at) {
                Some(page) => self.go_to_page(page, cx),
                // A click on the text of a column has nowhere to go.
                None if self.is_scrolling() => {}
                None => self.step(forward, cx),
            },
            Gesture::Dragging => self.release(cx),
            Gesture::Selecting { at, .. } => {
                if self.selection.as_ref().is_none_or(|selection| selection.range.is_empty()) {
                    self.selection = None;
                    self.want_edit(at, cx);
                    return;
                }
                if let Some(selection) = &mut self.selection
                    && let Some(chapter) = self.layout.chapters.get(selection.chapter)
                {
                    selection.range = whole_words(&chapter.source, &selection.range);
                }
                if self.selected_text().is_none_or(|text| text.trim().is_empty()) {
                    self.selection = None;
                }
                cx.emit(StageEvent::SelectionChanged);
                cx.notify();
            }
            Gesture::Thumb { .. } => cx.notify(),
            Gesture::None => {}
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.modifiers.control && self.is_veiled() {
            let delta = match event.delta {
                ScrollDelta::Pixels(delta) => f32::from(delta.y),
                ScrollDelta::Lines(delta) => delta.y,
            };
            if delta != 0.0 {
                if self.is_scrolling() {
                    // The line under the pointer is the one that is looked at.
                    let top = self.scroll.view.origin.y;
                    self.hold_line(Some(f32::from(event.position.y - top)));
                }
                resize_text(delta > 0.0, cx);
            }
            return;
        }
        if self.is_scrolling() {
            self.wheel(event, cx);
            return;
        }
        let delta = match event.delta {
            ScrollDelta::Pixels(delta) => f32::from(delta.y + delta.x) / 60.0,
            ScrollDelta::Lines(delta) => delta.y + delta.x,
        };
        let resting = self.turned_at.is_some_and(|at| at.elapsed() < WHEEL_REST);
        if resting || delta.signum() != self.wheel.signum() {
            self.wheel = 0.0;
        }
        if !resting {
            self.wheel += delta;
            if self.wheel.abs() >= 0.9 {
                let forward = self.wheel < 0.0;
                self.wheel = 0.0;
                self.step(forward, cx);
            }
        }
    }

    // ---- Editing a paragraph ----------------------------------------------------------

    /// Whether a click on the text is meant for the text.
    fn writable(&self) -> bool {
        self.edit_mode && !self.locked
    }

    /// Remembers the paragraph under a click, or the room for a new one.
    fn want_edit(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(hit) = self.hit(position) else { return };
        let face = &self.layout.faces[hit.page];
        let (Kind::Chapter(chapter), Some(page)) = (face.kind, &face.page) else { return };
        let layout = &self.layout.chapters[chapter];
        let spot = match page.block_at(hit.y) {
            Some(block) => {
                let source = &layout.blocks[block].source;
                let cursor = page.position_at(hit.x, hit.y).unwrap_or(source.end);
                Spot::Block { block: source.start, cursor: cursor.clamp(source.start, source.end) }
            }
            None if Some(hit.page) == self.layout.last_page(chapter) && hit.y >= page.bottom() => {
                Spot::End { y: hit.y }
            }
            None => return,
        };
        let source = layout.source.clone();
        self.wanted = Some(Wanted { chapter, source, page: hit.page, spot });
        cx.notify();
    }

    /// Opens the paragraph that was clicked, once the pages are up to date.
    fn edit_wanted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(wanted) = self.wanted.take().filter(|_| self.writable()) else { return };
        let Some(layout) = self.layout.chapters.get(wanted.chapter).cloned() else { return };
        let width = self.layout.style.text_area(Side::Left).width;
        let (page, range, area, cursor) = match wanted.spot {
            Spot::Block { block, cursor } => {
                let inside = cursor - block;
                let Some(start) = follow(&wanted.source, &layout.source, block) else { return };
                let Some(block) = layout.blocks.iter().position(|b| b.source.start == start) else {
                    return;
                };
                // A paragraph may go on over two pages: the one that was clicked comes first.
                let open = std::iter::once(wanted.page).chain(self.open_pages());
                let found = open.into_iter().find_map(|n| {
                    let face = self.layout.faces.get(n)?;
                    let page = face.page.as_ref()?;
                    let here = face.kind == Kind::Chapter(wanted.chapter);
                    Some((n, page.block_area(block).filter(|_| here)?))
                });
                let Some((page, area)) = found else { return };
                (page, layout.blocks[block].source.clone(), area, inside)
            }
            Spot::End { y } => {
                let Some(page) = self.layout.last_page(wanted.chapter) else { return };
                if !self.open_pages().contains(&page) {
                    return;
                }
                let text = self.layout.style.text_area(Side::Left);
                let height = self.layout.style.font_size * 6.0;
                let y = if self.is_scrolling() {
                    let printed = self.layout.faces[page].page.as_ref();
                    printed.map_or(0.0, |page| page.bottom()) + self.layout.style.font_size
                } else {
                    y.min(text.height - height).max(0.0)
                };
                let end = layout.source.len();
                (page, end..end, Rect { x: 0.0, y, width, height }, 0)
            }
        };
        self.clear_selection(cx);
        let text = layout.source[range.clone()].to_owned();
        let cursor = editing::cursor(&text, cursor);
        let area = Rect { x: 0.0, width, ..area };
        let input =
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 40).default_value(text));
        input.update(cx, |input, cx| input.set_cursor_position(cursor, window, cx));
        let events = cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Blur => this.commit_edit(cx),
            InputEvent::PressEnter { secondary: true, .. } => this.commit_edit(cx),
            _ => {}
        });
        self.editing = Some(Editing {
            chapter: wanted.chapter,
            page,
            area,
            range,
            source: layout.source.clone(),
            input,
            _events: events,
        });
        cx.notify();
    }

    pub fn commit_edit(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.take() else { return };
        cx.notify();
        let text = editing.input.read(cx).value().to_string();
        if text.trim() == editing.source[editing.range.clone()].trim() {
            return;
        }
        let Some(chapter) = self.layout.chapters.get(editing.chapter) else { return };
        cx.emit(StageEvent::Edited {
            chapter: chapter.id.clone(),
            source: editing.source,
            range: editing.range,
            text,
        });
    }

    fn edited_place(&self) -> Option<Reached> {
        let editing = self.editing.as_ref()?;
        let chapter = self.layout.chapters.get(editing.chapter)?.id.clone();
        Some(Reached::Text { chapter, at: editing.range.start })
    }

    /// The paragraph being edited may be elsewhere in a new layout, or have another shape.
    fn place_editor(&mut self) {
        let Some(editing) = &mut self.editing else { return };
        let Some(chapter) = self.layout.chapters.get(editing.chapter) else { return };
        if chapter.source != editing.source {
            return;
        }
        let width = self.layout.style.text_area(Side::Left).width;
        let start = editing.range.start;
        let block = chapter.blocks.iter().position(|block| block.source.start == start);
        let place = match block.filter(|_| !editing.range.is_empty()) {
            Some(block) => self.layout.faces.iter().enumerate().find_map(|(index, face)| {
                let page =
                    face.page.as_ref().filter(|_| face.kind == Kind::Chapter(editing.chapter));
                Some((index, page?.block_area(block)?))
            }),
            None => self.layout.last_page(editing.chapter).and_then(|index| {
                let size = self.layout.style.font_size;
                let y = self.layout.faces[index].page.as_ref()?.bottom() + size;
                Some((index, Rect { x: 0.0, y, width, height: size * 6.0 }))
            }),
        };
        if let Some((page, area)) = place {
            (editing.page, editing.area) = (page, Rect { x: 0.0, width, ..area });
        }
    }

    fn editor(&self, look: PageLook, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let editing = self.editing.as_ref()?;
        let geometry = self.pages()?;
        let bounds = self.on_screen(editing.page, editing.area)?;
        let style = &self.layout.style;
        let unit = if self.is_scrolling() { px(self.scroll.zoom) } else { geometry.unit };
        let paper = color(look.paper);
        let ink = color(look.ink);
        Some(
            div()
                .absolute()
                .left(bounds.origin.x - geometry.area.origin.x - EDITOR_PADDING.width)
                .top(bounds.origin.y - geometry.area.origin.y - EDITOR_PADDING.height)
                .w(bounds.size.width + EDITOR_PADDING.width * 2.0)
                .min_h(bounds.size.height + EDITOR_PADDING.height * 2.0)
                .rounded(px(6.0))
                .bg(paper)
                .border_1()
                .border_color(ink.opacity(0.35))
                .shadow_lg()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.editing = None;
                        window.focus(&this.focus, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .font_family(family(style.font, cx))
                .text_size(unit * style.font_size)
                .line_height(unit * style.font_size * style.line_height)
                .text_color(ink)
                .child(
                    Textarea::new(&editing.input)
                        .appearance(false)
                        .bordered(false)
                        .aria_label(tr!("book.edit_paragraph"))
                        .line_height(unit * style.font_size * style.line_height)
                        .text_color(ink)
                        .text_size(unit * style.font_size),
                ),
        )
    }

    // ---- Drawing ---------------------------------------------------------------------

    /// Draws the book in its place, or so that its closed cover fills `on_way`.
    fn paint(
        &mut self,
        window: &mut Window,
        cover: Option<Arc<RenderImage>>,
        look: PageLook,
        on_way: Option<Bounds<Pixels>>,
    ) {
        // Under a text that covers it, the book is closed, whatever that text shows.
        let covered = self.is_veiled();
        let read = covered.then(|| {
            (std::mem::replace(&mut self.spread, CLOSED), std::mem::take(&mut self.turns))
        });
        self.paint_book(window, cover, look, on_way);
        if let Some(read) = read {
            (self.spread, self.turns) = read;
        }
    }

    fn paint_book(
        &mut self,
        window: &mut Window,
        cover: Option<Arc<RenderImage>>,
        look: PageLook,
        on_way: Option<Bounds<Pixels>>,
    ) {
        let Some(geometry) = self.geometry else { return };
        let home = self.closed_cover(&geometry);
        let zoom = on_way.map_or(1.0, |cover| cover.size.width / home.size.width);
        let page = size(geometry.page.width * zoom, geometry.page.height * zoom);
        let mut spine = point(self.spine(&geometry), geometry.top);
        if let Some(cover) = on_way {
            spine = point(
                cover.origin.x + (spine.x - home.origin.x) * zoom,
                cover.origin.y + (spine.y - home.origin.y) * zoom,
            );
        }
        let paper = color(look.paper);
        let cloth = cloth(self.summary.cover.palette);
        // What shows on both sides of the sheets in the air.
        let (low, high) = match (self.turns.first(), self.turns.last()) {
            (Some(first), Some(last)) => (first.low, last.high),
            _ => (self.spread, self.spread),
        };
        let last = self.layout.last_spread().max(1) as f32;
        let read = (low.max(0) as f32 / last).clamp(0.0, 1.0);
        let thickness = self.thickness();
        let opening = match self.turns.first() {
            Some(turn) if turn.low == CLOSED => turn.sheet.flight.pose().progress,
            _ if low == CLOSED => 0.0,
            _ => 1.0,
        };
        // Closed, the cover lies on the pages. Open, it lies on the table.
        let raised = self.pile(&geometry) * (1.0 - ease_in_out(opening));
        let book = OpenBook {
            spine,
            page,
            cloth,
            paper,
            left: read * thickness,
            right: (1.0 - read) * thickness,
            open: opening,
            raised: raised * zoom,
            grounded: on_way.is_none(),
        };
        book.paint_under(window);

        let pixel = geometry.pixel();
        let sheet = Site {
            spine,
            pixel,
            page: (geometry.page.width / pixel, geometry.page.height / pixel),
            cloth: None,
            raised: 0.0,
            zoom,
        };
        let board = Site { cloth: Some(cloth), ..sheet };
        let endpaper = endpaper(cloth);
        let lining = Print::Lining(self.image(0).cloned(), endpaper);
        self.under.paint(window, &board, &Print::Under, &Print::Under);
        if low != CLOSED {
            // The very same board as when it turns.
            self.cover.flight = Flight::landed(Material::Board, true);
            self.cover.paint(window, &board, &Print::Cover(cover.clone()), &lining);
        }
        book.paint_sheets(window);

        let flat = |index: usize| {
            let x = if index.is_multiple_of(2) { spine.x - page.width } else { spine.x };
            (Bounds { origin: point(x, spine.y), size: page }, self.image(index))
        };
        // The endpaper is part of its board.
        if let Some(low) = usize::try_from(low).ok().filter(|low| *low > 0) {
            let (bounds, image) = flat(low * 2);
            paint_page(window, bounds, image, paper);
        }
        let below = usize::try_from(high).unwrap_or(0);
        let (bounds, image) = flat(below * 2 + 1);
        paint_page(window, bounds, image, paper);
        book.paint_block(window);
        if self.turns.is_empty() && !self.is_veiled() {
            self.paint_passages(look, window);
        }

        let resting = Site { raised: raised / pixel, ..board };
        if low == CLOSED && self.turns.is_empty() {
            self.cover.flight = Flight::landed(Material::Board, false);
            self.cover.paint(window, &resting, &Print::Cover(cover), &lining);
            return;
        }
        for at in self.painting_order() {
            let [front, back] = sides(self.turns[at].low, self.turns[at].high)
                .map(|page| page.map(|page| self.print(page, paper)));
            let back = back.unwrap_or(Print::Blank(paper));
            let turn = &mut self.turns[at];
            match front {
                Some(front) => turn.sheet.paint(window, &sheet, &front, &back),
                None if turn.high == 0 => {
                    turn.sheet.paint(window, &resting, &Print::Cover(cover.clone()), &lining);
                }
                // The cover opens with the pages that follow it.
                None => {
                    let back = Print::Lining(
                        self.textures
                            .get(&(turn.high as usize * 2))
                            .map(|texture| texture.image.clone()),
                        paper,
                    );
                    turn.sheet.paint(window, &resting, &Print::Cover(cover.clone()), &back);
                }
            }
        }
    }

    /// Sheets in the air, lowest first. The closer to the book, the lower: those standing
    /// upright are above the others.
    fn painting_order(&self) -> Vec<usize> {
        let mut order: Vec<_> = (0..self.turns.len()).collect();
        let lean = |at: usize| (self.turns[at].sheet.flight.pose().progress - 0.5).abs();
        order.sort_by(|a, b| lean(*b).total_cmp(&lean(*a)));
        order
    }

    /// What is printed on a page.
    fn print(&self, page: usize, paper: Hsla) -> Print {
        self.image(page).map_or(Print::Blank(paper), |image| Print::Image(image.clone()))
    }

    fn paint_passages(&self, look: PageLook, window: &mut Window) {
        let light = color(look.ink).l > 0.5;
        let tint = |h, s| Hsla { h, s, l: if light { 0.6 } else { 0.5 }, a: 0.26 };
        let mark = self.mark.as_ref().and_then(|mark| mark.found.as_ref());
        self.paint_passage(mark, tint(0.12, 0.9), window);
        self.paint_passage(self.selection.as_ref(), tint(0.58, 0.75), window);
    }

    fn paint_passage(&self, passage: Option<&Selection>, tint: Hsla, window: &mut Window) {
        let Some(selection) = passage else { return };
        for index in self.open_pages() {
            let Some(face) = self.layout.faces.get(index) else { continue };
            if face.kind != Kind::Chapter(selection.chapter) {
                continue;
            }
            let areas = face.page.iter().flat_map(|page| page.areas(&selection.range));
            for bounds in areas.filter_map(|area| self.on_screen(index, area)) {
                window.paint_quad(fill(bounds, tint));
            }
        }
    }

    /// Makes the choices printed on the closing page answer. They are part of the page, so
    /// that they turn with it.
    fn choices(&self, look: PageLook, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(geometry) = self.pages() else { return Vec::new() };
        if self.locked || !self.turns.is_empty() {
            return Vec::new();
        }
        let page = self
            .open_pages()
            .into_iter()
            .find(|page| self.layout.faces.get(*page).is_some_and(|f| f.kind == Kind::Closing));
        let Some(page) = page else { return Vec::new() };
        let ink = color(look.ink);
        let area = |entry| {
            let area = self.layout.faces[page].page.as_ref()?.entry_area(entry)?;
            self.on_screen(page, area)
        };
        let places = self.layout.choices.iter().enumerate();
        places
            .filter_map(|(entry, (choice, label))| {
                let (bounds, choice) = (area(entry)?, *choice);
                Some(
                    div()
                        .absolute()
                        .left(bounds.origin.x - geometry.area.origin.x)
                        .top(bounds.origin.y - geometry.area.origin.y)
                        .w(bounds.size.width)
                        .h(bounds.size.height)
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .id(("choice", entry))
                                .size_full()
                                .role(gpui::Role::Button)
                                .aria_label(label.clone())
                                .tab_index(0)
                                .cursor_pointer()
                                .hover(|this| this.bg(ink.opacity(0.07)))
                                .active(|this| this.bg(ink.opacity(0.13)))
                                .focus_visible(|this| {
                                    this.border_1().border_color(ink.opacity(0.7))
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    // The choice leaves the page: the keyboard goes back to it.
                                    window.focus(&this.focus, cx);
                                    cx.emit(StageEvent::Chosen(choice));
                                })),
                        )
                        .into_any_element(),
                )
            })
            .collect()
    }

    /// Buttons above the selected passage.
    fn bubble(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.locked || !self.turns.is_empty() || !matches!(self.gesture, Gesture::None) {
            return None;
        }
        let selection = self.selection.as_ref().filter(|s| !s.range.is_empty())?;
        let geometry = self.pages()?;
        let (page, rect) = self.open_pages().into_iter().find_map(|index| {
            let face = self.layout.faces.get(index)?;
            if face.kind != Kind::Chapter(selection.chapter) {
                return None;
            }
            Some((index, *face.page.as_ref()?.areas(&selection.range).first()?))
        })?;
        let bounds = self.on_screen(page, rect)?;
        let t = cx.tokens();
        let width = px(430.0);
        let left = (bounds.center().x - geometry.area.origin.x - width / 2.0)
            .clamp(px(8.0), (geometry.area.size.width - width - px(8.0)).max(px(8.0)));
        let above = bounds.origin.y - geometry.area.origin.y - px(46.0);
        let button = |id: &'static str, icon, label, action| {
            Button::new(id)
                .ghost()
                .small()
                .icon(Icon::new(icon))
                .label(label)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(StageEvent::Act(action))))
        };
        Some(
            h_flex()
                .absolute()
                .left(left)
                .top(above.max(px(4.0)))
                .w(width)
                .justify_center()
                .child(
                    h_flex()
                        .gap(px(2.0))
                        .p(px(4.0))
                        .rounded(px(12.0))
                        .bg(t.raised)
                        .border_1()
                        .border_color(t.line_strong)
                        .shadow_lg()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(button(
                            "rewrite",
                            IconName::PencilLine,
                            tr!("book.rewrite"),
                            PassageAction::Rewrite,
                        ))
                        .child(button(
                            "expand",
                            IconName::Plus,
                            tr!("book.expand"),
                            PassageAction::Expand,
                        ))
                        .child(button(
                            "shorten",
                            IconName::Scroll,
                            tr!("book.shorten"),
                            PassageAction::Shorten,
                        ))
                        .child(button(
                            "illustrate",
                            IconName::Image,
                            tr!("book.illustrate"),
                            PassageAction::Illustrate,
                        ))
                        .child(button(
                            "ask",
                            IconName::Sparkles,
                            tr!("book.ask"),
                            PassageAction::Ask,
                        )),
                )
                .with_animation(
                    "bubble",
                    gpui::Animation::new(Duration::from_millis(150)).with_easing(ease_out),
                    |this, t| this.opacity(t).mt(px(6.0 * (1.0 - t))),
                ),
        )
    }
}

/// Makes the text larger or smaller, where its size does not depend on that of the book.
pub fn resize_text(larger: bool, cx: &mut gpui::App) {
    change(cx, |settings| {
        let size = match settings.book.reader {
            Reader::Book => return,
            Reader::Scroll => &mut settings.book.scroll_size,
            Reader::Full => &mut settings.book.full_size,
        };
        *size = if larger { *size + 2 } else { size.saturating_sub(2) };
    });
}

/// Extends a range so it does not cut words in half.
fn whole_words(source: &str, range: &Range<usize>) -> Range<usize> {
    if range.is_empty() || source.get(range.clone()).is_none() {
        return range.clone();
    }
    let in_word = |c: &char| c.is_alphanumeric() || matches!(c, '\'' | '’' | '-');
    let selected = &source[range.clone()];
    let mut whole = range.clone();
    if selected.chars().next().is_some_and(|c| in_word(&c)) {
        let before = source[..range.start].chars().rev().take_while(in_word);
        whole.start -= before.map(char::len_utf8).sum::<usize>();
    }
    if selected.chars().next_back().is_some_and(|c| in_word(&c)) {
        let after = source[range.end..].chars().take_while(in_word);
        whole.end += after.map(char::len_utf8).sum::<usize>();
    }
    whole
}

fn color(color: bookmark_typeset::Color) -> Hsla {
    let channel = |value: u8| f32::from(value) / 255.0;
    Rgba { r: channel(color.0), g: channel(color.1), b: channel(color.2), a: 1.0 }.into()
}

/// Pages printed on the front and on the back of a sheet. A cover has none on its front.
fn sides(low: i32, high: i32) -> [Option<usize>; 2] {
    [
        usize::try_from(low).ok().map(|low| low * 2 + 1),
        usize::try_from(high).ok().map(|high| high * 2),
    ]
}

/// Paper glued inside the cover, tinted like its cloth.
fn endpaper(cloth: Hsla) -> Hsla {
    Hsla { s: cloth.s * 0.55, l: cloth.l * 0.55 + 0.34, ..cloth }
}

impl Render for Stage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let moves = self.tick(cx);
        let seconds = self.pace.next(Instant::now());
        let scrolls = self.is_scrolling() && self.tick_scroll(seconds, cx);
        let covers = self.is_veiled() && self.tick_veil(seconds);
        let changes = self.tick_change(seconds, window, cx);
        if !(scrolls || covers || changes) {
            self.pace.rest();
        }
        if moves || scrolls || covers || changes {
            window.request_animation_frame();
        }
        if self.wanted.is_some() && !self.outdated {
            cx.defer_in(window, Self::edit_wanted);
        }
        self.flat_turn = settings(cx).book.page_turn == PageTurn::Flat;
        let (cover, look) = self.looks(cx);
        let editor = self.editor(look, cx).map(IntoElement::into_any_element);
        let bubble = self.bubble(cx).map(IntoElement::into_any_element);
        let choices = self.choices(look, cx);
        let text = self.text_layers(look, cx);
        let stage = cx.entity();
        let painter = stage.clone();
        let cursor = if matches!(self.gesture, Gesture::Dragging) {
            CursorStyle::ClosedHand
        } else if self.over_text && self.writable() {
            CursorStyle::IBeam
        } else {
            CursorStyle::Arrow
        };
        div()
            .id("stage")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .role(gpui::Role::Document)
            .aria_label(self.summary.title.clone())
            .relative()
            .size_full()
            // Not clipped: a turning page comes towards the reader, over what is around.
            .cursor(cursor)
            .on_action(cx.listener(|this, _: &NextPage, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousPage, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &FirstPage, _, cx| this.go_to_page(0, cx)))
            .on_action(cx.listener(|this, _: &LastPage, _, cx| {
                this.go_to_page(this.layout.faces.len().saturating_sub(1), cx);
            }))
            .on_action(cx.listener(|this, _: &LineDown, _, cx| this.scroll_lines(2.0, cx)))
            .on_action(cx.listener(|this, _: &LineUp, _, cx| this.scroll_lines(-2.0, cx)))
            .on_action(|_: &LargerText, _, cx| resize_text(true, cx))
            .on_action(|_: &SmallerText, _, cx| resize_text(false, cx))
            .on_action(cx.listener(|this, _: &StopEditing, _, cx| {
                if this.edit_mode {
                    this.set_edit_mode(false, cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_scroll(cx.listener(Self::scroll))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        stage.update(cx, |stage, cx| stage.measure(bounds, window, cx));
                    },
                    move |_, (), window, cx| {
                        painter.update(cx, |stage, _| {
                            if stage.travelling {
                                return;
                            }
                            if stage.leaves_book() {
                                stage.with_past(|stage| stage.paint(window, cover, look, None));
                            } else if stage.shows_book() {
                                stage.paint(window, cover, look, None);
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(text)
            .children(choices)
            .when_some(editor, |this, editor| this.child(editor))
            .when_some(bubble, |this, bubble| this.child(bubble))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sheet_carries_two_pages_that_follow_each_other() {
        assert_eq!(sides(0, 1), [Some(1), Some(2)]);
        assert_eq!(sides(3, 4), [Some(7), Some(8)]);
        // A cover, then a jump to another chapter.
        assert_eq!(sides(CLOSED, 0), [None, Some(0)]);
        assert_eq!(sides(2, 9), [Some(5), Some(18)]);
    }

    #[test]
    fn selections_keep_words_whole() {
        let source = "L’été dernier, elle partit.";
        let at = |text: &str| {
            let start = source.find(text).unwrap();
            start..start + text.len()
        };
        assert_eq!(&source[whole_words(source, &at("té der"))], "L’été dernier");
        assert_eq!(&source[whole_words(source, &at(", el"))], ", elle");
        assert_eq!(whole_words(source, &(3..3)), 3..3);
    }
}
