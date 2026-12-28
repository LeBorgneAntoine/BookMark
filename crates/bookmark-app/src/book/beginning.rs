//! Creating a book: an idea, a few characters, and the AI completes the rest.

use bookmark_core::{
    Library, Result,
    attachment::Attachment,
    book::BookDetails,
    context::{ContextData, ContextKind},
    id::BookId,
};
use bookmark_ui::{ActiveTokens as _, IconName, Row, Toggle, icon_button};
use gpui::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{
    Icon, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState, Textarea, TextareaState},
    v_flex,
};

use super::forms::{area, field, line};
use crate::{
    dialogs::{Form, report},
    files::{Files, invitation, takes_files},
    preferences::settings,
    services::services,
    settings::Page,
    shell::{Destination, navigate},
    tr,
};

/// Longest description sent to the agents as a character's line. The rest is in its details.
const LINE: usize = 160;

/// Emitted when the book exists.
pub struct Created {
    pub book: BookId,
    /// What the author asked for, or `None` to leave the book empty.
    pub idea: Option<String>,
    /// What it can read or look at.
    pub files: Vec<Attachment>,
}

struct Person {
    /// Stays the same when others are removed.
    key: usize,
    name: Entity<InputState>,
    about: Entity<TextareaState>,
}

/// A character as typed. Both parts may be empty.
#[derive(Debug, Clone, PartialEq)]
struct Sketch {
    name: String,
    about: String,
}

pub struct NewBookForm {
    idea: Entity<TextareaState>,
    files: Entity<Files>,
    people: Vec<Person>,
    next_key: usize,
    /// Whether the story will go on by itself after its beginning.
    auto: bool,
    /// Whether the AI can work: it needs a key.
    ready: bool,
    scroll: gpui::ScrollHandle,
}

impl EventEmitter<Created> for NewBookForm {}

impl NewBookForm {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let idea = area("", tr!("beginning.idea_hint"), (6, 12), window, cx);
        idea.update(cx, |idea, cx| idea.focus(window, cx));
        let files = cx.new(Files::in_form);
        cx.observe(&files, |_, _, cx| cx.notify()).detach();
        let ready = services(cx).secrets.api_key().is_ok_and(|key| key.is_some());
        Self {
            idea,
            files,
            people: Vec::new(),
            next_key: 0,
            auto: false,
            ready,
            scroll: gpui::ScrollHandle::new(),
        }
    }

    fn add_person(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = line("", tr!("beginning.name_hint"), window, cx);
        name.update(cx, |name, cx| name.focus(window, cx));
        let about = area("", tr!("beginning.about_hint"), (1, 5), window, cx);
        self.people.push(Person { key: self.next_key, name, about });
        self.next_key += 1;
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    fn create(&self, with_ai: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if with_ai && self.files.read(cx).is_reading() {
            return false;
        }
        let idea = self.idea.read(cx).value().trim().to_owned();
        let people: Vec<_> = self
            .people
            .iter()
            .map(|person| Sketch {
                name: person.name.read(cx).value().trim().to_owned(),
                about: person.about.read(cx).value().trim().to_owned(),
            })
            .collect();
        let details = BookDetails {
            title: tr!("beginning.untitled").into(),
            author: settings(cx).general.author_name.clone(),
            language: rust_i18n::locale().to_string(),
            synopsis: synopsis(&idea, &people, &tr!("beginning.nameless")),
            ..Default::default()
        };
        let auto = with_ai && self.auto;
        let library = services(cx).library.clone();
        let saved = save(&library, details, &people, auto).and_then(|book| {
            // Only the AI has a use for them.
            let files = if with_ai { self.files.read(cx).keep(&library, &book)? } else { vec![] };
            Ok((book, files))
        });
        match saved {
            Ok((book, files)) => {
                cx.emit(Created { book, idea: with_ai.then_some(idea), files });
                true
            }
            Err(error) => {
                report(&error, window, cx);
                false
            }
        }
    }
}

/// The idea, with the characters who have no name yet: they cannot be remembered on their
/// own before the AI names them.
fn synopsis(idea: &str, people: &[Sketch], nameless: &str) -> String {
    let mut text = idea.to_owned();
    for person in people.iter().filter(|p| p.name.is_empty() && !p.about.is_empty()) {
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&format!("{nameless} {}", person.about));
    }
    text
}

fn character(person: &Sketch) -> ContextData {
    let line = person.about.split_whitespace().collect::<Vec<_>>().join(" ");
    let (summary, details) = if line.chars().count() <= LINE {
        (line, String::new())
    } else {
        let start: String = line.chars().take(LINE).collect();
        let start = start.rsplit_once(' ').map_or(start.as_str(), |(start, _)| start);
        (format!("{start}…"), person.about.clone())
    };
    ContextData {
        kind: ContextKind::Character,
        name: person.name.clone(),
        summary,
        // What the author wrote must be known from the first line on.
        pinned: !details.is_empty(),
        details,
        related: Vec::new(),
        portrait: None,
    }
}

fn save(library: &Library, details: BookDetails, people: &[Sketch], auto: bool) -> Result<BookId> {
    let book = library.create_book(details)?;
    for person in people.iter().filter(|person| !person.name.is_empty()) {
        library.save_context(&book.id, None, character(person))?;
    }
    if auto {
        library.start_auto(&book.id)?;
    }
    Ok(book.id)
}

impl Form for NewBookForm {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.create(true, window, cx)
    }
}

impl Render for NewBookForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens();
        let people: Vec<_> = self
            .people
            .iter()
            .map(|person| {
                let key = person.key;
                h_flex()
                    .w_full()
                    .items_start()
                    .gap_2()
                    .child(div().w(px(180.0)).flex_none().child(Input::new(&person.name)))
                    .child(
                        // Padded to stand exactly as high as the name while it has one line.
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Textarea::new(&person.about).small().px(px(2.0)).py(px(3.0))),
                    )
                    .child(
                        icon_button(("remove-person", key), IconName::X, tr!("beginning.remove"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.people.retain(|person| person.key != key);
                                cx.notify();
                            })),
                    )
            })
            .collect();
        let view = cx.entity();
        let add = Button::new("add-person")
            .small()
            .icon(Icon::new(IconName::Plus))
            .label(tr!("beginning.add_person"))
            .on_click(cx.listener(|this, _, window, cx| this.add_person(window, cx)));
        let pasted = self.files.clone();
        let attach = Button::new("attach")
            .small()
            .icon(Icon::new(IconName::Paperclip))
            .label(tr!("files.attach"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.files.update(cx, |files, cx| files.choose(cx));
            }));
        let idea = v_flex()
            .relative()
            .gap_2()
            .child(Textarea::new(&self.idea).on_paste(move |clipboard, _, cx| {
                pasted.update(cx, |files, cx| files.paste(clipboard, cx))
            }))
            .child(self.files.clone())
            .child(h_flex().child(attach))
            .children(invitation(&self.files, cx));
        let focused = self.idea.clone();
        let dropped = move |window: &mut Window, cx: &mut gpui::App| {
            focused.update(cx, |idea, cx| idea.focus(window, cx));
        };
        let form = v_flex()
            .relative()
            .gap_4()
            .child(field(tr!("beginning.idea"), idea, cx))
            .child(field(
                tr!("beginning.people"),
                v_flex()
                    .gap_2()
                    .when(!people.is_empty(), |this| {
                        this.child(
                            v_flex()
                                .id("people")
                                .track_scroll(&self.scroll)
                                .gap_2()
                                // Room for the ring of the focused field, which would be cut.
                                .p(px(4.0))
                                .m(px(-4.0))
                                .max_h(px(230.0))
                                .overflow_y_scroll()
                                .children(people),
                        )
                    })
                    .child(h_flex().child(add)),
                cx,
            ))
            .child(
                div().text_size(rems(0.9)).text_color(t.soft).child(tr!("beginning.explanation")),
            )
            .child(Row::new(tr!("auto.title")).hint(tr!("auto.hint")).child(Toggle::new(
                "auto-story",
                tr!("auto.title"),
                self.auto,
                move |auto, _, cx| {
                    view.update(cx, |this, cx| {
                        this.auto = auto;
                        cx.notify();
                    });
                },
            )))
            .when(!self.ready, |this| {
                this.child(
                    h_flex()
                        .gap_3()
                        .p_3()
                        .rounded(px(10.0))
                        .bg(t.hover)
                        .child(Icon::new(IconName::Key).small())
                        .child(div().flex_1().min_w_0().child(tr!("ai.no_key")))
                        .child(
                            Button::new("add-key")
                                .small()
                                .label(tr!("talk.open_settings"))
                                .on_click(|_, window, cx| {
                                    window.close_dialog(cx);
                                    navigate(Destination::Settings(Page::Ai), window, cx);
                                }),
                        ),
                )
            })
            .child(
                // The label, not the button around it, is aligned with the text above.
                h_flex().ml(px(-8.0)).child(
                    Button::new("without-ai")
                        .ghost()
                        .small()
                        .label(tr!("beginning.without_ai"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if this.create(false, window, cx) {
                                window.close_dialog(cx);
                            }
                        })),
                ),
            );
        takes_files(form, &self.files, dropped, cx)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bookmark_storage::FileBookStore;

    use super::*;

    fn sketch(name: &str, about: &str) -> Sketch {
        Sketch { name: name.into(), about: about.into() }
    }

    #[test]
    fn everything_the_author_typed_reaches_the_book() {
        let folder = tempfile::tempdir().unwrap();
        let library = Library::new(Arc::new(FileBookStore::new(folder.path()).unwrap()));
        let long = "Works nights. ".repeat(30);
        let people = [
            sketch("Odile", "41, examiner"),
            sketch("", "a brother who lies"),
            sketch("Bo", ""),
            sketch("", ""),
            sketch("Ansel", long.trim()),
        ];
        let details = BookDetails {
            title: "Untitled".into(),
            synopsis: synopsis("Nine tests.", &people, "Unnamed:"),
            ..Default::default()
        };
        let id = save(&library, details, &people, true).unwrap();
        assert!(library.book(&id).unwrap().auto.on);
        let synopsis = library.book(&id).unwrap().details.synopsis;
        assert_eq!(synopsis, "Nine tests.\n\nUnnamed: a brother who lies");
        let entries = library.context(&id).unwrap();
        let names: Vec<_> = entries.iter().map(|entry| entry.data.name.as_str()).collect();
        assert_eq!(names, ["Odile", "Bo", "Ansel"]);
        assert_eq!(entries[0].data.summary, "41, examiner");
        assert!(!entries[0].data.pinned);
        let ansel = &entries[2].data;
        assert!(ansel.pinned && ansel.details == long.trim());
        assert!(ansel.summary.ends_with('…') && ansel.summary.chars().count() <= LINE + 1);
    }

    #[test]
    fn an_empty_form_leaves_everything_to_the_ai() {
        assert_eq!(synopsis("", &[sketch("", "")], "Unnamed:"), "");
        assert_eq!(synopsis("", &[sketch("", "a cat")], "Unnamed:"), "Unnamed: a cat");
    }
}
