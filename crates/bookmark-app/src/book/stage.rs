//! The open book: draws it, turns its pages, selects and edits its text.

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
        Faces, OpenBook, leaf_shadows, paint_leaf, paint_page,
        shape::{BOARD, PAPER, leaf, progress_at},
    },
    motion::{Tween, ease_in_out, ease_out},
};
use gpui::{
    AnimationExt as _, App, AppContext as _, Bounds, Context, CursorStyle, Entity, EventEmitter,
    FocusHandle, Hsla, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point, Render,
    RenderImage, Rgba, ScrollDelta, ScrollEvent, Size, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, actions, canvas, div, fill, point,
    prelude::FluentBuilder as _, px, size,
};
use gpui_component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, Textarea, TextareaState},
};

use super::layout::{BookLayout, CLOSED, Composer, Kind, spread_of};
use crate::{
    covers::{cloth, covers},
    fonts::family,
    preferences::{page_look, settings},
    press::texture,
    services::services,
    tr,
};

actions!(stage, [NextPage, PreviousPage, FirstPage, LastPage]);

pub const KEY_CONTEXT: &str = "Stage";
/// How far the boards stick out around the pages, in page units.
const OVERHANG: f32 = 9.0;
/// Space the text area keeps around its text.
const EDITOR_PADDING: Size<Pixels> = Size { width: px(12.0), height: px(8.0) };
const WHEEL_REST: Duration = Duration::from_millis(280);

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
    Act(PassageAction),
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

/// A leaf between spread `low` and the next one. It lies on the right at 0 and on the left
/// at 1.
struct Turn {
    low: i32,
    high: i32,
    motion: Tween,
    easing: fn(f32) -> f32,
    dragged: bool,
}

enum Gesture {
    None,
    /// Pressed in a margin: a click or the start of a drag.
    Pressed {
        at: Point<Pixels>,
        forward: bool,
    },
    Dragging {
        previous: f32,
        speed: f32,
    },
    Selecting {
        anchor: usize,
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
    spread: i32,
    turn: Option<Turn>,
    textures: HashMap<usize, Texture>,
    drawing: bool,
    geometry: Option<Geometry>,
    gesture: Gesture,
    selection: Option<Selection>,
    editing: Option<Editing>,
    locked: bool,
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
            turn: None,
            textures: HashMap::new(),
            drawing: false,
            geometry: None,
            gesture: Gesture::None,
            selection: None,
            editing: None,
            locked: false,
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
            self.editing = None;
        }
        cx.notify();
    }

    pub fn set_layout(&mut self, layout: Arc<BookLayout>, cx: &mut Context<Self>) {
        self.layout = layout;
        self.spread = self.layout.clamp(self.spread);
        if self.turn.as_ref().is_some_and(|turn| turn.high > self.layout.last_spread()) {
            self.turn = None;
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
        self.draw_pages(cx);
        cx.notify();
    }

    /// The spread that is open, or will be once the page has turned.
    pub fn spread(&self) -> i32 {
        match &self.turn {
            Some(turn) if turn.motion.target() > 0.5 => turn.high,
            Some(turn) => turn.low,
            None => self.spread,
        }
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

    // ---- Turning pages ---------------------------------------------------------------

    pub fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let target = self.spread() + if forward { 1 } else { -1 };
        self.go(target, cx);
    }

    /// Opens a spread, turning a single leaf however far it is.
    pub fn go(&mut self, target: i32, cx: &mut Context<Self>) {
        self.finish_turn();
        let target = self.layout.clamp(target);
        if target == self.spread {
            cx.notify();
            return;
        }
        self.leave(cx);
        let book = &settings(cx).book;
        if book.page_turn == PageTurn::Instant || cx.reduce_motion() || self.geometry.is_none() {
            self.spread = target;
        } else {
            let (low, high) = (self.spread.min(target), self.spread.max(target));
            let (from, to) = if target == high { (0.0, 1.0) } else { (1.0, 0.0) };
            let duration = self.duration(low == CLOSED, cx);
            self.turn = Some(Turn {
                low,
                high,
                motion: Tween::new(from, to, duration, cx),
                easing: ease_in_out,
                dragged: false,
            });
        }
        self.turned_at = Some(Instant::now());
        self.draw_pages(cx);
        cx.emit(StageEvent::Moved);
        cx.notify();
    }

    fn duration(&self, board: bool, cx: &App) -> Duration {
        let millis = match settings(cx).book.turn_speed {
            TurnSpeed::Fast => 380,
            TurnSpeed::Normal => 640,
            TurnSpeed::Slow => 1000,
        };
        Duration::from_millis(if board { millis * 5 / 4 } else { millis })
    }

    fn finish_turn(&mut self) {
        if let Some(turn) = self.turn.take() {
            self.spread = if turn.motion.target() > 0.5 { turn.high } else { turn.low };
        }
    }

    /// Forgets what belongs to the pages about to be left.
    fn leave(&mut self, cx: &mut Context<Self>) {
        self.commit_edit(cx);
        self.clear_selection(cx);
    }

    fn drag(&mut self, forward: bool, x: f32, cx: &mut Context<Self>) {
        self.finish_turn();
        let (low, high) =
            if forward { (self.spread, self.spread + 1) } else { (self.spread - 1, self.spread) };
        if low < CLOSED || high > self.layout.last_spread() {
            return;
        }
        self.leave(cx);
        let progress = self.dragged_progress(low, x);
        self.turn =
            Some(Turn { low, high, motion: Tween::at(progress), easing: ease_out, dragged: true });
        self.gesture = Gesture::Dragging { previous: progress, speed: 0.0 };
        self.draw_pages(cx);
    }

    fn dragged_progress(&self, low: i32, x: f32) -> f32 {
        progress_at(x, if low == CLOSED { BOARD } else { PAPER })
    }

    fn drop_leaf(&mut self, speed: f32, cx: &mut Context<Self>) {
        let Some(turn) = &self.turn else { return };
        let board = turn.low == CLOSED;
        let progress = turn.motion.target();
        // A flick decides, otherwise the leaf falls on the nearest side.
        let to = if speed.abs() > 0.012 { speed > 0.0 } else { progress > 0.5 };
        let to = if to { 1.0 } else { 0.0 };
        let left = (to - progress).abs().max(0.25);
        let duration = self.duration(board, cx).mul_f32(left);
        if let Some(turn) = &mut self.turn {
            turn.motion = Tween::new(progress, to, duration, cx);
            turn.dragged = false;
        }
        cx.emit(StageEvent::Moved);
        cx.notify();
    }

    // ---- Page images -----------------------------------------------------------------

    /// Pages needed now or soon, most urgent first.
    fn wanted(&self) -> Vec<usize> {
        let mut spreads = Vec::with_capacity(5);
        if let Some(turn) = &self.turn {
            spreads.extend([turn.high, turn.low]);
        }
        let spread = self.spread();
        spreads.extend([spread, spread + 1, spread - 1]);
        let mut pages: Vec<usize> = Vec::with_capacity(10);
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
        let width = (f32::from(area.size.width) - 56.0) / (PAGE_WIDTH * 2.0 + OVERHANG * 2.0);
        let height = (f32::from(area.size.height) - 44.0) / (PAGE_HEIGHT + OVERHANG * 2.0);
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

    fn progress(&self) -> Option<(i32, i32, f32)> {
        let turn = self.turn.as_ref()?;
        Some((turn.low, turn.high, turn.motion.value_with(turn.easing)))
    }

    /// The fold. A closed book is centred on its cover.
    ///
    /// Always between two pixels, like the columns of a turning leaf: one that straddles
    /// two pixels is drawn over both, and shows as a line.
    fn spine(&self, geometry: &Geometry) -> Pixels {
        let open = match self.progress() {
            Some((CLOSED, _, progress)) => ease_in_out(progress),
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
        self.commit_edit(cx);
        if self.turn.as_ref().is_some_and(|turn| turn.dragged) {
            return;
        }
        self.finish_turn();
        let Some(geometry) = self.geometry else { return };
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
            (Kind::Contents, Some(page)) if hit.inside => {
                if let Some(start) =
                    page.entry_at(hit.y).and_then(|entry| self.layout.first_page(entry))
                {
                    self.go(spread_of(start), cx);
                }
            }
            (Kind::Chapter(chapter), Some(page)) if hit.inside => {
                if event.click_count == 2 {
                    self.edit_at(chapter, &hit, window, cx);
                    return;
                }
                self.clear_selection(cx);
                if let Some(anchor) = page.position_at(hit.x, hit.y) {
                    self.selection = Some(Selection { chapter, range: anchor..anchor });
                    self.gesture = Gesture::Selecting { anchor };
                }
            }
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
            return;
        }
        let Some(geometry) = self.geometry else { return };
        let x = (event.position.x - self.spine(&geometry)) / geometry.page.width;
        match self.gesture {
            Gesture::Pressed { at, forward } if (event.position.x - at.x).abs() > px(5.0) => {
                self.drag(forward, x, cx);
            }
            Gesture::Dragging { previous, .. } => {
                let Some(low) = self.turn.as_ref().map(|turn| turn.low) else { return };
                let progress = self.dragged_progress(low, x);
                self.gesture = Gesture::Dragging { previous: progress, speed: progress - previous };
                if let Some(turn) = &mut self.turn {
                    turn.motion = Tween::at(progress);
                }
            }
            Gesture::Selecting { anchor } => {
                let Some(selection) = &self.selection else { return };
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

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        match std::mem::replace(&mut self.gesture, Gesture::None) {
            Gesture::Pressed { forward, .. } => self.step(forward, cx),
            Gesture::Dragging { speed, .. } => self.drop_leaf(speed, cx),
            Gesture::Selecting { .. } => {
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

    fn edit_at(&mut self, chapter: usize, hit: &Hit, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked {
            return;
        }
        self.clear_selection(cx);
        let Some(page) = self.layout.faces[hit.page].page.clone() else { return };
        let layout = self.layout.chapters[chapter].clone();
        let width = self.layout.style.text_area(Side::Left).width;
        let block = page.block_at(hit.y);
        let (range, area) = match block.and_then(|b| Some((b, page.block_area(b)?))) {
            Some((block, area)) => (layout.blocks[block].source.clone(), area),
            // Below the text: a new paragraph.
            None if Some(hit.page) == self.layout.last_page(chapter) => {
                let end = layout.source.len();
                let height = self.layout.style.font_size * 6.0;
                let text = self.layout.style.text_area(Side::Left);
                let y = hit.y.min(text.height - height).max(0.0);
                (end..end, Rect { x: 0.0, y, width, height })
            }
            None => return,
        };
        let text = layout.source[range.clone()].to_owned();
        let area = Rect { x: 0.0, width, ..area };
        let input =
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 40).default_value(text));
        input.update(cx, |input, cx| input.focus(window, cx));
        let events = cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Blur => this.commit_edit(cx),
            InputEvent::PressEnter { secondary: true, .. } => this.commit_edit(cx),
            _ => {}
        });
        self.editing = Some(Editing {
            chapter,
            page: hit.page,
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

    fn paint(&self, window: &mut Window, cover: Option<Arc<RenderImage>>, look: PageLook) {
        let Some(geometry) = self.geometry else { return };
        let page = geometry.page;
        let spine = point(self.spine(&geometry), geometry.top);
        let paper = color(look.paper);
        let cloth = cloth(self.summary.cover.palette);
        let (low, high, progress) = match self.progress() {
            Some(turn) => turn,
            None if self.spread == CLOSED => (CLOSED, 0, 0.0),
            None => (self.spread, self.spread, 0.0),
        };
        let last = self.layout.last_spread().max(1) as f32;
        let read = (low.max(0) as f32 / last).clamp(0.0, 1.0);
        // A book gets thicker as it is written.
        let thickness = (0.3 + last / 40.0).min(1.0);
        let book = OpenBook {
            spine,
            page,
            cloth,
            paper,
            left: read * thickness,
            right: (1.0 - read) * thickness,
            left_board: low != CLOSED,
        };
        book.paint_under(window);

        let flat = |index: usize| {
            let x = if index.is_multiple_of(2) { spine.x - page.width } else { spine.x };
            (Bounds { origin: point(x, spine.y), size: page }, self.image(index))
        };
        if let Ok(low) = usize::try_from(low) {
            let (bounds, image) = flat(low * 2);
            paint_page(window, bounds, image, if low == 0 { endpaper(cloth) } else { paper });
        }
        if let Ok(high) = usize::try_from(high) {
            let (bounds, image) = flat(high * 2 + 1);
            paint_page(window, bounds, image, paper);
        }
        if self.turn.is_none() {
            self.paint_selection(window, look);
        }
        if low == high {
            return;
        }

        // One device pixel each.
        let pixel = geometry.pixel();
        if low == CLOSED {
            // The cover is a little larger than the pages.
            let unit = geometry.unit;
            let board = size(page.width + unit * OVERHANG, page.height + unit * OVERHANG * 2.0);
            let origin = point(spine.x, spine.y - unit * OVERHANG);
            let columns = leaf(progress, BOARD, pixel / board.width);
            leaf_shadows(window, spine, page, &columns, progress, pixel);
            let back = self.image(0).cloned();
            let faces = Faces { front: cover, back, paper: endpaper(cloth) };
            paint_leaf(window, origin, board, &columns, &faces);
        } else {
            let bend = if self.flat_turn { BOARD } else { PAPER };
            let columns = leaf(progress, bend, pixel / page.width);
            leaf_shadows(window, spine, page, &columns, progress, pixel);
            let front = usize::try_from(low).ok().and_then(|low| self.image(low * 2 + 1));
            let back = usize::try_from(high).ok().and_then(|high| self.image(high * 2));
            let faces = Faces { front: front.cloned(), back: back.cloned(), paper };
            paint_leaf(window, spine, page, &columns, &faces);
        }
    }

    fn paint_selection(&self, window: &mut Window, look: PageLook) {
        let (Some(selection), Ok(spread)) = (&self.selection, usize::try_from(self.spread)) else {
            return;
        };
        let ink = color(look.ink);
        let tint = Hsla { h: 0.58, s: 0.75, l: if ink.l > 0.5 { 0.6 } else { 0.5 }, a: 0.26 };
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

    /// Buttons above the selected passage.
    fn bubble(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.locked || self.turn.is_some() || !matches!(self.gesture, Gesture::None) {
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

/// Paper glued inside the cover, tinted like its cloth.
fn endpaper(cloth: Hsla) -> Hsla {
    Hsla { s: cloth.s * 0.55, l: cloth.l * 0.55 + 0.34, ..cloth }
}

impl Render for Stage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(turn) = &self.turn {
            if turn.motion.is_done() && !turn.dragged {
                self.finish_turn();
                self.draw_pages(cx);
            } else if !turn.dragged {
                window.request_animation_frame();
            }
        }
        let look = page_look(&settings(cx).book);
        self.flat_turn = settings(cx).book.page_turn == PageTurn::Flat;
        let width = self.geometry.map_or(960, |geometry| geometry.width).min(1400);
        let summary = self.summary.clone();
        let cover = covers(cx).update(cx, |covers, cx| covers.get(&summary, width, cx));
        let editor = self.editor(look, cx).map(IntoElement::into_any_element);
        let bubble = self.bubble(cx).map(IntoElement::into_any_element);
        let stage = cx.entity();
        let painter = stage.clone();
        let cursor = if matches!(self.gesture, Gesture::Dragging { .. }) {
            CursorStyle::ClosedHand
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
                    move |_, (), window, cx| painter.read(cx).paint(window, cover, look),
                )
                .absolute()
                .size_full(),
            )
            .when_some(editor, |this, editor| this.child(editor))
            .when_some(bubble, |this, bubble| this.child(bubble))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
