//! The open book: draws it and turns its pages. In edit mode, selects and edits its text.

use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use bookmark_core::{
    book::BookSummary,
    id::ChapterId,
    settings::{PageTurn, TurnSpeed},
};
use bookmark_typeset::{Block, Color, PAGE_HEIGHT, PAGE_WIDTH, PageLook, Place, Rect, Side};
use bookmark_ui::{
    ActiveTokens as _, IconName,
    book::{
        Flight, Material, OpenBook, Place as Site, Print, RIM, Standing, TurningSheet, paint_page,
    },
    motion::{ease_in_out, ease_out},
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

use super::{
    closing::Choice,
    editing::{self, Spot, Wanted, follow},
    layout::{BookLayout, CLOSED, Composer, Kind, spread_of},
};
use crate::{
    covers::{Seen, cloth, covers},
    fonts::family,
    preferences::{page_look, settings},
    press::texture,
    services::services,
    tr,
};

actions!(stage, [NextPage, PreviousPage, FirstPage, LastPage, StopEditing]);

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

pub enum StageEvent {
    /// Another spread is open, or about to be.
    Moved,
    SelectionChanged,
    /// Edit mode was turned on or off.
    ModeChanged,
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
        let place = self.layout.follow(self.spread, &layout);
        let moved = place != self.spread;
        self.layout = layout;
        self.spread = self.layout.clamp(place);
        if moved {
            // Sheets in the air know the pages by their old numbers.
            self.land_all(cx);
            cx.emit(StageEvent::Moved);
        } else if self.turns.last().is_some_and(|turn| turn.high > self.layout.last_spread()) {
            self.land_all(cx);
        }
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
        (self.travelling, self.folding, self.spread) = (true, false, CLOSED);
        cx.notify();
    }

    /// The book goes back to the shelf. It closes on the way, and the author's place in it
    /// does not change.
    pub fn depart(&mut self, cx: &mut Context<Self>) {
        self.leave(cx);
        (self.travelling, self.folding) = (true, true);
        if self.spread != CLOSED {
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
        self.spread == CLOSED && self.turns.is_empty()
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

    /// The spread that is open, or will be once the page has turned.
    pub fn spread(&self) -> i32 {
        self.spread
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
        if let Some(page) = page {
            self.go(spread_of(page), cx);
        }
    }

    // ---- Turning pages ---------------------------------------------------------------

    pub fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let target = self.spread() + if forward { 1 } else { -1 };
        self.go(target, cx);
    }

    /// Opens a spread, turning a single sheet however far it is.
    pub fn go(&mut self, target: i32, cx: &mut Context<Self>) {
        let target = self.layout.clamp(target);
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
                if low < CLOSED || high > self.layout.last_spread() {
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

    /// Draws the next page image that is missing or out of date, then goes on until none is.
    fn draw_pages(&mut self, cx: &mut Context<Self>) {
        if self.drawing {
            return;
        }
        let Some(geometry) = self.geometry else { return };
        let look = page_look(&settings(cx).book);
        let wanted = self.wanted();
        let next = wanted.iter().copied().find(|page| {
            self.textures.get(page).is_none_or(|texture| {
                texture.width != geometry.width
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
        let width = geometry.width;
        let drawn = services(cx).press.run({
            let face = face.clone();
            move |typesetter| {
                let scale = width as f32 / PAGE_WIDTH;
                let composer = composer.lock().unwrap_or_else(PoisonError::into_inner);
                let place = Place { number: page, folio: face.folio.as_deref() };
                let content = face.page.as_deref();
                let images = composer.images();
                let image = typesetter.render(content, &layout.style, look, place, scale, images);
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
        if self.geometry != Some(geometry) {
            self.geometry = Some(geometry);
            self.draw_pages(cx);
        }
    }

    /// The fold. A closed book is centred on its cover.
    ///
    /// Always between two pixels: pages that straddle them would be blurred.
    fn spine(&self, geometry: &Geometry) -> Pixels {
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
        let geometry = self.geometry?;
        let spread = usize::try_from(self.spread).ok()?;
        let y = (position.y - geometry.top) / geometry.unit;
        let x = (position.x - geometry.center) / geometry.unit;
        if !(0.0..PAGE_HEIGHT).contains(&y) || x.abs() >= PAGE_WIDTH {
            return None;
        }
        let (page, side, x) = if x < 0.0 {
            (2 * spread, Side::Left, x + PAGE_WIDTH)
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
        let geometry = self.geometry?;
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
        let Some(geometry) = self.geometry.filter(|_| !self.travelling) else { return };
        if !self.turns.is_empty() {
            // Between two pages, a press can only be for the next one, or to catch this one.
            if self.held().is_none() {
                let forward = event.position.x > self.spine(&geometry);
                self.gesture = Gesture::Pressed { at: event.position, forward };
            }
            return;
        }
        if self.spread == CLOSED {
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
        let Some(geometry) = self.geometry else { return };
        let x = (event.position.x - self.spine(&geometry)) / geometry.page.width;
        let y = (event.position.y - geometry.top) / geometry.page.height;
        match self.gesture {
            Gesture::Pressed { at, forward } if (event.position.x - at.x).abs() > px(5.0) => {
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
                Some(page) => self.go(spread_of(page), cx),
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
            Gesture::None => {}
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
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
                let [left, right] = sides(self.spread, self.spread);
                let found = [Some(wanted.page), left, right].into_iter().flatten().find_map(|n| {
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
                if !sides(self.spread, self.spread).contains(&Some(page)) {
                    return;
                }
                let text = self.layout.style.text_area(Side::Left);
                let height = self.layout.style.font_size * 6.0;
                let y = y.min(text.height - height).max(0.0);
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

    fn editor(&self, look: PageLook, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let editing = self.editing.as_ref()?;
        let geometry = self.geometry?;
        let bounds = self.on_screen(editing.page, editing.area)?;
        let style = &self.layout.style;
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
                .text_size(geometry.unit * style.font_size)
                .line_height(geometry.unit * style.font_size * style.line_height)
                .text_color(ink)
                .child(
                    Textarea::new(&editing.input)
                        .appearance(false)
                        .bordered(false)
                        .aria_label(tr!("book.edit_paragraph"))
                        .line_height(geometry.unit * style.font_size * style.line_height)
                        .text_color(ink)
                        .text_size(geometry.unit * style.font_size),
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
        if self.turns.is_empty() {
            let light = color(look.ink).l > 0.5;
            let tint = |h, s| Hsla { h, s, l: if light { 0.6 } else { 0.5 }, a: 0.26 };
            let mark = self.mark.as_ref().and_then(|mark| mark.found.as_ref());
            self.paint_passage(mark, tint(0.12, 0.9), window);
            self.paint_passage(self.selection.as_ref(), tint(0.58, 0.75), window);
        }

        let print = |page: usize| match self.textures.get(&page) {
            Some(texture) => Print::Image(texture.image.clone()),
            None => Print::Blank(paper),
        };
        let resting = Site { raised: raised / pixel, ..board };
        if low == CLOSED && self.turns.is_empty() {
            self.cover.flight = Flight::landed(Material::Board, false);
            self.cover.paint(window, &resting, &Print::Cover(cover), &lining);
            return;
        }
        // The closer to the book, the lower: those standing upright are above the others.
        let mut order: Vec<_> = (0..self.turns.len())
            .map(|at| (at, (self.turns[at].sheet.flight.pose().progress - 0.5).abs()))
            .collect();
        order.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (at, _) in order {
            let turn = &mut self.turns[at];
            let [front, back] = sides(turn.low, turn.high);
            let back = back.map_or(Print::Blank(paper), print);
            match front {
                Some(front) => turn.sheet.paint(window, &sheet, &print(front), &back),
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

    fn paint_passage(&self, passage: Option<&Selection>, tint: Hsla, window: &mut Window) {
        let (Some(selection), Ok(spread)) = (passage, usize::try_from(self.spread)) else {
            return;
        };
        for index in [2 * spread, 2 * spread + 1] {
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
        let (Some(geometry), Ok(spread)) = (self.geometry, usize::try_from(self.spread)) else {
            return Vec::new();
        };
        if self.locked || !self.turns.is_empty() {
            return Vec::new();
        }
        let page = [2 * spread, 2 * spread + 1]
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
        let geometry = self.geometry?;
        let spread = usize::try_from(self.spread).ok()?;
        let (page, rect) = [2 * spread, 2 * spread + 1].into_iter().find_map(|index| {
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
        if self.tick(cx) {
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
            .on_action(cx.listener(|this, _: &FirstPage, _, cx| this.go(0, cx)))
            .on_action(cx.listener(|this, _: &LastPage, _, cx| this.go(i32::MAX, cx)))
            .on_action(cx.listener(|this, _: &StopEditing, _, cx| this.set_edit_mode(false, cx)))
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
                            if !stage.travelling {
                                stage.paint(window, cover, look, None);
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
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
