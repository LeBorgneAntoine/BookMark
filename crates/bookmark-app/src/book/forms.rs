//! Forms about a book, a chapter and what agents remember.

use bookmark_core::{
    Error, Library, Result,
    book::{Book, BookDetails, ChapterMeta, Division},
    context::{ContextData, ContextEntry, ContextKind},
    id::{BookId, ChapterId, ContextId},
};
use bookmark_typeset::PALETTES;
use bookmark_ui::{
    ActiveTokens as _, Choice, ChoiceState, Dropdown, IconName, Swatch, Toggle, caption, choose,
};
use gpui::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{
    Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState, Textarea, TextareaState},
    v_flex,
};

use super::portraits::{Portraits, face};
use crate::{
    covers::cloth,
    dialogs::{Form, report},
    preferences::settings,
    services::services,
    tr,
};

/// Emitted when a form was saved.
pub struct Saved<T>(pub T);

pub fn field(label: SharedString, control: impl IntoElement, cx: &gpui::App) -> gpui::Div {
    v_flex().w_full().gap(px(5.0)).child(caption(label, cx)).child(control)
}

pub fn line(
    value: &str,
    placeholder: SharedString,
    window: &mut Window,
    cx: &mut gpui::App,
) -> Entity<InputState> {
    let value = SharedString::from(value.to_owned());
    cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(value))
}

pub fn area(
    value: &str,
    placeholder: SharedString,
    rows: (usize, usize),
    window: &mut Window,
    cx: &mut gpui::App,
) -> Entity<TextareaState> {
    let value = SharedString::from(value.to_owned());
    cx.new(|cx| {
        TextareaState::new(window, cx)
            .auto_grow(rows.0, rows.1)
            .placeholder(placeholder)
            .default_value(value)
    })
}

/// Languages a story can be written in, each in its own words.
const STORY_LANGUAGES: [(&str, &str); 12] = [
    ("en", "English"),
    ("fr", "Français"),
    ("es", "Español"),
    ("de", "Deutsch"),
    ("it", "Italiano"),
    ("pt", "Português"),
    ("nl", "Nederlands"),
    ("sv", "Svenska"),
    ("da", "Dansk"),
    ("pl", "Polski"),
    ("cs", "Čeština"),
    ("tr", "Türkçe"),
];

pub struct BookForm {
    book: BookId,
    title: Entity<InputState>,
    author: Entity<InputState>,
    genre: Entity<InputState>,
    language: Entity<ChoiceState>,
    division: Entity<ChoiceState>,
    synopsis: Entity<TextareaState>,
    style_guide: Entity<TextareaState>,
    palette: u8,
    picture: bool,
}

impl EventEmitter<Saved<BookId>> for BookForm {}

impl BookForm {
    pub fn new(book: &Book, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Book { details, cover, .. } = book;
        let divisions = Division::ALL
            .map(|division| Choice::new(division.as_str(), division_name(division)))
            .into_iter()
            .collect();
        let languages =
            STORY_LANGUAGES.map(|(tag, name)| Choice::new(tag, name)).into_iter().collect();
        let title = line(&details.title, tr!("form.title_hint"), window, cx);
        title.update(cx, |title, cx| title.focus(window, cx));
        Self {
            title,
            author: line(&details.author, tr!("form.author_hint"), window, cx),
            genre: line(&details.genre, tr!("form.genre_hint"), window, cx),
            language: choose(languages, &details.language, false, window, cx),
            division: choose(divisions, details.division.as_str(), false, window, cx),
            synopsis: area(&details.synopsis, tr!("form.synopsis_hint"), (3, 7), window, cx),
            style_guide: area(&details.style_guide, tr!("form.style_hint"), (2, 6), window, cx),
            palette: cover.palette,
            picture: cover.image.is_some(),
            book: book.id.clone(),
        }
    }

    fn save(&self, library: &Library, cx: &gpui::App) -> Result<BookId> {
        let details = BookDetails {
            title: self.title.read(cx).value().to_string(),
            author: self.author.read(cx).value().to_string(),
            genre: self.genre.read(cx).value().to_string(),
            synopsis: self.synopsis.read(cx).value().to_string(),
            style_guide: self.style_guide.read(cx).value().to_string(),
            language: self
                .language
                .read(cx)
                .selected_value()
                .map_or_else(|| "en".into(), ToString::to_string),
            division: self
                .division
                .read(cx)
                .selected_value()
                .and_then(|name| Division::from_name(name))
                .unwrap_or_default(),
        };
        let book = library.update_details(&self.book, details)?;
        if book.cover.palette != self.palette {
            library.set_cover(&book.id, book.cover.image.clone(), Some(self.palette))?;
        }
        Ok(book.id)
    }
}

impl Form for BookForm {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.title.read(cx).value().trim().is_empty() {
            self.title.update(cx, |title, cx| title.focus(window, cx));
            report(&Error::Invalid("title".into()), window, cx);
            return false;
        }
        if services(cx).is_busy(&self.book) {
            report(&Error::Busy, window, cx);
            return false;
        }
        match self.save(&services(cx).library, cx) {
            Ok(id) => {
                cx.emit(Saved(id));
                true
            }
            Err(error) => {
                report(&error, window, cx);
                false
            }
        }
    }
}

impl Render for BookForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let swatches = (0..PALETTES.len() as u8).map(|index| {
            let label = tr!("form.binding_number", number = index + 1);
            let pick = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                this.palette = index;
                cx.notify();
            });
            Swatch::new(("palette", usize::from(index)), cloth(index), label, pick)
                .selected(self.palette == index)
        });
        v_flex()
            .gap_4()
            .child(field(tr!("form.title"), Input::new(&self.title), cx))
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(field(tr!("form.author"), Input::new(&self.author), cx).flex_1())
                    .child(field(tr!("form.genre"), Input::new(&self.genre), cx).flex_1()),
            )
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(
                        field(
                            tr!("form.division"),
                            Dropdown::new(&self.division, tr!("form.division")),
                            cx,
                        )
                        .flex_1(),
                    )
                    .child(
                        field(
                            tr!("form.language"),
                            Dropdown::new(&self.language, tr!("form.language")),
                            cx,
                        )
                        .flex_1(),
                    ),
            )
            .child(field(tr!("form.synopsis"), Textarea::new(&self.synopsis), cx))
            .child(field(tr!("form.style"), Textarea::new(&self.style_guide), cx))
            .child(field(tr!("form.binding"), h_flex().gap(px(3.0)).children(swatches), cx).when(
                self.picture,
                |this| {
                    let soft = cx.tokens().soft;
                    this.child(
                        div()
                            .text_size(rems(0.86))
                            .text_color(soft)
                            .child(tr!("form.binding_under_picture")),
                    )
                },
            ))
    }
}

fn division_name(division: Division) -> SharedString {
    rust_i18n::t!(format!("form.divisions.{}", division.as_str())).into_owned().into()
}

pub struct ChapterForm {
    book: BookId,
    chapter: Option<ChapterId>,
    title: Entity<InputState>,
    summary: Entity<TextareaState>,
}

impl EventEmitter<Saved<ChapterId>> for ChapterForm {}

impl ChapterForm {
    pub fn new(
        book: BookId,
        chapter: Option<&ChapterMeta>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (title, summary) =
            chapter.map_or(("", ""), |chapter| (&chapter.title, &chapter.summary));
        let title = line(title, tr!("form.chapter_title_hint"), window, cx);
        title.update(cx, |title, cx| title.focus(window, cx));
        Self {
            book,
            chapter: chapter.map(|chapter| chapter.id.clone()),
            title,
            summary: area(summary, tr!("form.chapter_summary_hint"), (4, 10), window, cx),
        }
    }
}

impl Form for ChapterForm {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let services = services(cx);
        let title = self.title.read(cx).value();
        let summary = self.summary.read(cx).value();
        let saved = if services.is_busy(&self.book) {
            Err(Error::Busy)
        } else {
            match &self.chapter {
                Some(id) => {
                    services.library.update_chapter(&self.book, id, Some(&title), Some(&summary))
                }
                None => services.library.create_chapter(&self.book, &title, &summary, None),
            }
        };
        match saved {
            Ok(chapter) => {
                cx.emit(Saved(chapter.id));
                true
            }
            Err(error) => {
                report(&error, window, cx);
                false
            }
        }
    }
}

impl Render for ChapterForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex().gap_4().child(field(tr!("form.title"), Input::new(&self.title), cx)).child(field(
            tr!("form.chapter_summary"),
            Textarea::new(&self.summary),
            cx,
        ))
    }
}

pub fn kind_icon(kind: ContextKind) -> IconName {
    match kind {
        ContextKind::Character => IconName::User,
        ContextKind::Place => IconName::MapPin,
        ContextKind::Relationship => IconName::Heart,
        ContextKind::Event => IconName::CalendarDays,
        ContextKind::Object => IconName::Box,
        ContextKind::Lore => IconName::Scroll,
        ContextKind::Note => IconName::StickyNote,
    }
}

pub fn kind_name(kind: ContextKind, plural: bool) -> SharedString {
    let number = if plural { "many" } else { "one" };
    rust_i18n::t!(format!("context.kinds.{}.{number}", kind.as_str())).into_owned().into()
}

pub struct ContextForm {
    book: BookId,
    entry: Option<ContextId>,
    kind: ContextKind,
    name: Entity<InputState>,
    summary: Entity<InputState>,
    details: Entity<TextareaState>,
    pinned: bool,
    related: Vec<ContextId>,
    portraits: Entity<Portraits>,
    /// Whether a new character is drawn once it is saved.
    draw: bool,
    /// Everything this entry can be linked to.
    others: Vec<(ContextId, ContextKind, SharedString)>,
}

impl EventEmitter<Saved<ContextId>> for ContextForm {}

impl ContextForm {
    pub fn new(
        book: BookId,
        kind: ContextKind,
        entry: Option<&ContextEntry>,
        all: &[ContextEntry],
        portraits: Entity<Portraits>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let empty = ContextData {
            kind,
            name: String::new(),
            summary: String::new(),
            details: String::new(),
            pinned: false,
            related: Vec::new(),
            portrait: None,
        };
        let data = entry.map_or(&empty, |entry| &entry.data);
        let name = line(&data.name, tr!("context.name_hint"), window, cx);
        name.update(cx, |name, cx| name.focus(window, cx));
        let id = entry.map(|entry| entry.id.clone());
        cx.observe(&portraits, |_, _, cx| cx.notify()).detach();
        Self {
            draw: settings(cx).ai.portraits,
            portraits,
            book,
            kind: data.kind,
            name,
            summary: line(&data.summary, tr!("context.summary_hint"), window, cx),
            details: area(&data.details, tr!("context.details_hint"), (5, 12), window, cx),
            pinned: data.pinned,
            related: data.related.clone(),
            others: all
                .iter()
                .filter(|other| Some(&other.id) != id.as_ref())
                .map(|other| (other.id.clone(), other.data.kind, other.data.name.clone().into()))
                .collect(),
            entry: id,
        }
    }
}

impl ContextForm {
    /// Whether to draw the character just added. `None` if there is nobody new to draw.
    pub fn wants_portrait(&self) -> Option<bool> {
        (self.entry.is_none() && self.kind == ContextKind::Character).then_some(self.draw)
    }

    /// The portrait of a character, with what can be done about it.
    fn portrait(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.kind != ContextKind::Character {
            return None;
        }
        let t = cx.tokens();
        let Some(id) = self.entry.clone() else {
            return Some(
                h_flex()
                    .justify_between()
                    .gap_4()
                    .child(
                        v_flex().child(tr!("portrait.draw")).child(
                            div()
                                .text_size(rems(0.86))
                                .text_color(t.soft)
                                .child(tr!("portrait.draw_hint")),
                        ),
                    )
                    .child(Toggle::new(
                        "draw-portrait",
                        tr!("portrait.draw"),
                        self.draw,
                        cx.processor(|this, draw, _, cx| {
                            this.draw = draw;
                            cx.notify();
                        }),
                    ))
                    .into_any_element(),
            );
        };
        let name = self.name.read(cx).value().to_string();
        let picture = face(&self.portraits, Some(&id), &name, px(104.0), window, cx);
        let portraits = self.portraits.read(cx);
        let (has, busy) = (portraits.has(&id), portraits.is_drawing(&id));
        let failure = portraits.failure(&id);
        let removed = id.clone();
        Some(
            h_flex()
                .gap_4()
                .child(picture)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .items_start()
                        .child(
                            Button::new("draw-portrait")
                                .small()
                                .icon(Icon::new(IconName::WandSparkles))
                                .label(if has {
                                    tr!("portrait.redraw")
                                } else {
                                    tr!("portrait.draw")
                                })
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.portraits
                                        .update(cx, |portraits, cx| portraits.draw(id.clone(), cx));
                                })),
                        )
                        .when(has, |this| {
                            this.child(
                                Button::new("remove-portrait")
                                    .small()
                                    .ghost()
                                    .icon(Icon::new(IconName::X))
                                    .label(tr!("portrait.remove"))
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let result = this.portraits.update(cx, |portraits, cx| {
                                            portraits.remove(&removed, cx)
                                        });
                                        if let Err(error) = result {
                                            report(&error, window, cx);
                                        }
                                    })),
                            )
                        })
                        .child(
                            div()
                                .text_size(rems(0.86))
                                .text_color(if failure.is_some() { t.danger } else { t.soft })
                                .child(failure.unwrap_or_else(|| tr!("portrait.from_notes"))),
                        ),
                )
                .into_any_element(),
        )
    }
}

impl Form for ContextForm {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let services = services(cx);
        let data = ContextData {
            kind: self.kind,
            name: self.name.read(cx).value().to_string(),
            summary: self.summary.read(cx).value().to_string(),
            details: self.details.read(cx).value().to_string(),
            pinned: self.pinned,
            related: self.related.clone(),
            // What is drawn stays with its character.
            portrait: None,
        };
        let saved = if services.is_busy(&self.book) {
            Err(Error::Busy)
        } else {
            services.library.save_context(&self.book, self.entry.clone(), data)
        };
        match saved {
            Ok(entry) => {
                cx.emit(Saved(entry.id));
                true
            }
            Err(error) => {
                report(&error, window, cx);
                false
            }
        }
    }
}

impl Render for ContextForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens();
        // A face comes first; the wish for one, after what it is drawn from.
        let portrait = self.portrait(window, cx);
        let (face, wish) = if self.entry.is_some() { (portrait, None) } else { (None, portrait) };
        let kinds = ContextKind::ALL.map(|kind| {
            Button::new(kind.as_str())
                .small()
                .icon(Icon::new(kind_icon(kind)))
                .label(kind_name(kind, false))
                .map(|this| if self.kind == kind { this.primary() } else { this.ghost() })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.kind = kind;
                    cx.notify();
                }))
        });
        let others = self.others.iter().enumerate().map(|(index, (id, kind, name))| {
            let linked = self.related.contains(id);
            let id = id.clone();
            h_flex()
                .id(("related", index))
                .role(gpui::Role::CheckBox)
                .aria_label(name.clone())
                .aria_toggled(linked.into())
                .gap_1()
                .px_2()
                .py(px(3.0))
                .rounded_full()
                .border_1()
                .text_size(rems(0.86))
                .cursor_pointer()
                .border_color(if linked { t.accent } else { t.line_strong })
                .text_color(if linked { t.text } else { t.soft })
                .when(linked, |this| this.bg(t.accent.opacity(0.14)))
                .hover(|this| this.text_color(t.text))
                .on_click(cx.listener(move |this, _, _, cx| {
                    match this.related.iter().position(|other| *other == id) {
                        Some(at) => {
                            this.related.remove(at);
                        }
                        None => this.related.push(id.clone()),
                    }
                    cx.notify();
                }))
                .child(Icon::new(kind_icon(*kind)).xsmall())
                .child(name.clone())
        });
        let others: Vec<_> = others.collect();
        v_flex()
            .gap_4()
            .child(h_flex().flex_wrap().gap_1().children(kinds))
            .children(face)
            .child(field(tr!("context.name"), Input::new(&self.name), cx))
            .child(field(tr!("context.summary"), Input::new(&self.summary), cx))
            .child(field(tr!("context.details"), Textarea::new(&self.details), cx))
            .when(!others.is_empty(), |this| {
                let list = h_flex()
                    .id("related-list")
                    .flex_wrap()
                    .gap_1()
                    .max_h(px(110.0))
                    .overflow_y_scroll()
                    .children(others);
                this.child(field(tr!("context.related"), list, cx))
            })
            .children(wish)
            .child(
                h_flex()
                    .justify_between()
                    .gap_4()
                    .child(
                        v_flex().child(tr!("context.pinned")).child(
                            div()
                                .text_size(rems(0.86))
                                .text_color(t.soft)
                                .child(tr!("context.pinned_hint")),
                        ),
                    )
                    .child(Toggle::new(
                        "pinned",
                        tr!("context.pinned"),
                        self.pinned,
                        cx.processor(|this, pinned, _, cx| {
                            this.pinned = pinned;
                            cx.notify();
                        }),
                    )),
            )
    }
}
