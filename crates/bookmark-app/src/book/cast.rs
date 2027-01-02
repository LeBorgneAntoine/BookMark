//! The panel that says who is on the pages being read, and why they are there.
//!
//! It shows nothing the reader has not read: neither the memory of the story, which is full
//! of secrets, nor what comes after these pages.

use std::{collections::HashMap, time::Duration};

use bookmark_core::{
    cast::{Present, Standing, present, standing},
    id::ChapterId,
};
use bookmark_ui::{ActiveTokens as _, IconName, badge, caption, empty_state};
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Task, Window, div,
    prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{
    Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    spinner::Spinner,
    v_flex,
};

use super::{BookView, Panel, portraits::face};
use crate::{i18n::describe_code, preferences::settings, services::services, tr};

const FACE: f32 = 62.0;
/// How long somebody stays on a page they read.
const SETTLED: Duration = Duration::from_millis(1200);
/// A chapter shorter than this has no scenes yet.
const TOO_SHORT: usize = 200;
/// Text that has to be added to a chapter before it is worth reading again.
const WORTH_READING: usize = 300;

/// What is being asked about the chapters.
#[derive(Default)]
pub struct Asking {
    now: Option<ChapterId>,
    soon: Option<Task<()>>,
    /// Length of each chapter when it was last read, so that nothing is asked twice.
    read: HashMap<ChapterId, usize>,
    failures: HashMap<ChapterId, &'static str>,
    /// Whose card is open.
    shown: Option<String>,
}

impl BookView {
    /// Who is on the pages being read.
    fn people(&self, cx: &gpui::App) -> Vec<Present> {
        let stage = self.stage.read(cx);
        let mut people: Vec<Present> = Vec::new();
        for (index, seen) in stage.text_on_screen() {
            let Some(chapter) = stage.layout().chapters.get(index) else { continue };
            let meta = self.book.chapters.iter().find(|meta| meta.id == chapter.id);
            let cast = meta.and_then(|meta| meta.cast.as_ref());
            let earlier = self.book.chapters.iter().take_while(|meta| meta.id != chapter.id);
            let earlier: Vec<_> = earlier.filter_map(|meta| meta.cast.as_ref()).collect();
            for mut one in present(&self.context, cast, &chapter.source, &seen) {
                one.standing = standing(earlier.iter().copied(), &one.name, one.standing);
                match people.iter_mut().find(|other| other.name == one.name) {
                    Some(other) if other.only_named && !one.only_named => *other = one,
                    Some(_) => {}
                    None => people.push(one),
                }
            }
        }
        people
    }

    /// The first chapter on screen whose scenes nobody has read yet, or not that far.
    fn unexplained(&self, cx: &gpui::App) -> Option<(ChapterId, usize)> {
        let stage = self.stage.read(cx);
        let draft = self.run.as_ref().and_then(|run| run.progress.draft.as_ref());
        stage.text_on_screen().into_iter().find_map(|(index, seen)| {
            let chapter = stage.layout().chapters.get(index)?;
            let meta = self.book.chapters.iter().find(|meta| meta.id == chapter.id)?;
            if chapter.source.len() < TOO_SHORT {
                return None;
            }
            let explained = meta
                .cast
                .as_ref()
                .is_some_and(|cast| cast.ranked && cast.explains(&chapter.source, &seen));
            // What is still being written will be read once it is there.
            let writing = draft.is_some_and(|draft| draft.chapter == chapter.id);
            let read = self.asking.read.get(&chapter.id).copied();
            let same = read.is_some_and(|read| read.abs_diff(chapter.source.len()) < WORTH_READING);
            (!explained && !writing && !same).then(|| (chapter.id.clone(), chapter.source.len()))
        })
    }

    /// Has the chapter on screen read while the panel is open, to say why people are there.
    /// Only once the reader stays: chapters they leaf through are not worth paying for.
    pub(super) fn ask_about_cast(&mut self, cx: &mut Context<Self>) {
        if self.panel != Some(Panel::Cast) || !settings(cx).ai.cast_notes {
            self.asking.soon = None;
            return;
        }
        self.asking.soon = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLED).await;
            let _ = this.update(cx, |this, cx| this.ask_now(cx));
        }));
    }

    fn ask_now(&mut self, cx: &mut Context<Self>) {
        if self.panel != Some(Panel::Cast)
            || self.asking.now.is_some()
            || self.composing
            || self.reloading
            || self.travelling
            || self.away
            || self.edges.guided
            || !settings(cx).ai.cast_notes
        {
            return;
        }
        let Some((chapter, length)) = self.unexplained(cx) else { return };
        self.asking.read.insert(chapter.clone(), length);
        self.asking.now = Some(chapter.clone());
        self.asking.failures.remove(&chapter);
        let services = services(cx);
        let worker = services.clone();
        let (book, asked) = (self.book.id.clone(), chapter.clone());
        let ai = settings(cx).ai.clone();
        let noted = services.spawn(async move { worker.agent.note_cast(&book, &asked, &ai).await });
        cx.spawn(async move |this, cx| {
            let result = noted.await;
            let _ = this.update(cx, |this, cx| {
                this.asking.now = None;
                // The reader may be in another chapter by now.
                this.ask_about_cast(cx);
                match result {
                    Ok(Ok(())) => this.reload(cx),
                    Ok(Err(error)) => {
                        tracing::warn!(%error, "the characters could not be explained");
                        this.asking.failures.insert(chapter, error.code());
                    }
                    Err(error) => tracing::error!(%error, "the characters were given up"),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn ask_again(&mut self, cx: &mut Context<Self>) {
        for chapter in std::mem::take(&mut self.asking.failures).into_keys() {
            self.asking.read.remove(&chapter);
        }
        self.ask_now(cx);
        cx.notify();
    }

    pub(super) fn render_cast(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = cx.tokens();
        let people = if self.panel == Some(Panel::Cast) { self.people(cx) } else { Vec::new() };
        let (named, here): (Vec<_>, Vec<_>) =
            people.into_iter().partition(|person| person.only_named);
        let empty = named.is_empty() && here.is_empty();
        let mut cards: Vec<AnyElement> = Vec::new();
        for person in &here {
            cards.push(self.person(person, window, cx).into_any_element());
        }
        if !named.is_empty() {
            cards.push(caption(tr!("cast.named"), cx).px_2().pt_3().pb_1().into_any_element());
            for person in &named {
                cards.push(self.person(person, window, cx).into_any_element());
            }
        }
        let on_screen: Vec<_> = {
            let stage = self.stage.read(cx);
            let chapters = stage.text_on_screen().into_iter();
            chapters.filter_map(|(index, _)| Some(stage.layout().chapters.get(index)?.id.clone()))
        }
        .collect();
        let asking = self.asking.now.as_ref().is_some_and(|chapter| on_screen.contains(chapter));
        let failure = on_screen.iter().find_map(|chapter| self.asking.failures.get(chapter));
        let failure = failure.map(|code| describe_code(code));
        v_flex()
            .size_full()
            .text_color(t.text)
            .child(
                h_flex()
                    .h(px(44.0))
                    .px_3()
                    .flex_none()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(tr!("cast.title"))),
            )
            .when(empty && !asking && failure.is_none(), |this| {
                this.child(div().pt(px(70.0)).child(empty_state(
                    IconName::Users,
                    tr!("cast.empty"),
                    tr!("cast.empty_hint"),
                    cx,
                )))
            })
            .when(!empty || asking, |this| {
                this.child(
                    v_flex()
                        .id("cast")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .gap(px(2.0))
                        .px_2()
                        .pb_4()
                        .children(cards)
                        .when(asking, |this| {
                            this.child(
                                h_flex()
                                    .gap_2()
                                    .px_2()
                                    .pt_3()
                                    .text_size(rems(0.86))
                                    .text_color(t.soft)
                                    .child(Spinner::new().small())
                                    .child(div().flex_1().min_w_0().child(tr!("cast.reading"))),
                            )
                        }),
                )
            })
            .when_some(failure, |this, failure| {
                this.child(
                    v_flex()
                        .flex_none()
                        .gap_2()
                        .items_start()
                        .p_3()
                        .border_t_1()
                        .border_color(t.line)
                        .text_size(rems(0.86))
                        .text_color(t.soft)
                        .child(tr!("cast.failed", reason = failure))
                        .child(
                            Button::new("ask-again")
                                .small()
                                .label(tr!("common.retry"))
                                .on_click(cx.listener(|this, _, _, cx| this.ask_again(cx))),
                        ),
                )
            })
    }

    fn person(
        &self,
        person: &Present,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = cx.tokens();
        let open = self.asking.shown.as_deref() == Some(person.name.as_str());
        let name = person.name.clone();
        let id = person.entry.as_ref();
        // The words of the book are told from what is said about them.
        let (text, quoted) = match (&person.why, &person.excerpt) {
            (Some(why), _) => (SharedString::from(why.clone()), false),
            (None, Some(excerpt)) => (excerpt.clone().into(), true),
            (None, None) => (SharedString::default(), false),
        };
        let badges = badges(&person.standing);
        let label = badges.iter().fold(person.name.clone(), |label, (text, _)| label + ", " + text);
        let badges = badges.into_iter().map(|(text, icon)| badge(text, icon, cx));
        let badges: Vec<_> = badges.collect();
        let words = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(2.0))
            .child(div().font_weight(FontWeight::MEDIUM).child(person.name.clone()))
            .when(!badges.is_empty(), |this| {
                this.child(h_flex().w_full().flex_wrap().gap_1().py(px(2.0)).children(badges))
            })
            .when(!text.is_empty(), |this| {
                this.child(
                    div()
                        .text_size(rems(0.88))
                        .text_color(t.soft)
                        .when(quoted, |this| this.italic())
                        .child(text),
                )
            });
        let small = face(&self.portraits, id, &person.name, px(FACE), window, cx);
        let large = open.then(|| {
            let (has, busy, failure) = id.map_or((false, false, None), |id| {
                let portraits = self.portraits.read(cx);
                (portraits.has(id), portraits.is_drawing(id), portraits.failure(id))
            });
            let drawn = id.cloned();
            v_flex()
                .gap_2()
                .items_start()
                .when(has, |this| {
                    this.child(face(&self.portraits, id, &person.name, px(278.0), window, cx))
                })
                .when_some(failure, |this, failure| {
                    this.child(div().text_size(rems(0.86)).text_color(t.danger).child(failure))
                })
                .when_some(drawn, |this, id| {
                    this.child(
                        Button::new("draw-face")
                            .small()
                            .ghost()
                            .icon(Icon::new(IconName::WandSparkles))
                            .label(if has { tr!("portrait.redraw") } else { tr!("portrait.draw") })
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.portraits
                                    .update(cx, |portraits, cx| portraits.draw(id.clone(), cx));
                            })),
                    )
                })
        });
        v_flex()
            .id(SharedString::from(format!("person-{name}")))
            .role(gpui::Role::Button)
            .aria_label(label)
            .tab_index(0)
            .w_full()
            .gap_3()
            .p_2()
            .rounded(px(10.0))
            .cursor_pointer()
            .hover(|this| this.bg(t.hover))
            .when(open, |this| this.bg(t.raised))
            .on_click(cx.listener(move |this, _, _, cx| {
                let shown = &mut this.asking.shown;
                *shown = (shown.as_ref() != Some(&name)).then(|| name.clone());
                cx.notify();
            }))
            .child(h_flex().items_start().gap_3().child(small).child(words))
            .children(large)
    }
}

/// What the badges of somebody say: first what they are to the main characters, then their
/// place in the world.
fn badges(standing: &Standing) -> Vec<(SharedString, Option<IconName>)> {
    let main = standing.main.then(|| (tr!("cast.main"), Some(IconName::Star)));
    let tie =
        (!standing.tie.is_empty()).then(|| (standing.tie.clone().into(), Some(IconName::Link)));
    let role = (!standing.role.is_empty()).then(|| (standing.role.clone().into(), None));
    [main, tie, role].into_iter().flatten().collect()
}
