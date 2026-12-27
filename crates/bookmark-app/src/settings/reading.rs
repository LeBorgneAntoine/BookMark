use bookmark_core::settings::{Margins, PageTurn, Paper, ParagraphStyle, Reader, TurnSpeed};
use bookmark_typeset::{BookFont, NoImages, Opening, PAGE_HEIGHT, PAGE_WIDTH, Place};
use bookmark_ui::{
    Choice, ChoiceState, Dropdown, IconName, Row, Section, Toggle, choose, icon_button,
};
use gpui::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement as _, SharedString, Styled as _,
    Window, div, img, prelude::FluentBuilder as _, px,
};
use gpui_component::{Disableable as _, Sizable as _, h_flex, v_flex};

use super::{SettingsView, appearance::pick};
use crate::{
    preferences::{change, page_look, page_style, settings},
    press::texture,
    services::services,
    tr,
};

const PREVIEW: f32 = 300.0;

pub(super) fn font_choices(
    current: &str,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> Entity<ChoiceState> {
    let fonts = BookFont::ALL.iter().map(|font| Choice::new(font.key, font.family)).collect();
    choose(fonts, current, false, window, cx)
}

/// A number with buttons to lower and raise it.
fn stepper(
    id: &'static str,
    name: SharedString,
    text: String,
    (value, step, least, most): (u32, u32, u32, u32),
    store: fn(u32, &mut App),
) -> impl IntoElement {
    let button = |side: &'static str, icon, label, to: u32| {
        icon_button(SharedString::from(format!("{id}-{side}")), icon, label)
            .small()
            .disabled(to == value)
            .on_click(move |_, _, cx| store(to, cx))
    };
    let less = tr!("reading.less", name = name);
    let more = tr!("reading.more", name = name);
    h_flex()
        .gap_1()
        .child(button("less", IconName::ChevronDown, less, value.saturating_sub(step).max(least)))
        .child(div().w(px(52.0)).text_center().child(text))
        .child(button("more", IconName::ChevronUp, more, (value + step).min(most)))
}

impl SettingsView {
    /// Draws a real page with the current settings.
    pub(super) fn draw_preview(&mut self, cx: &mut Context<Self>) {
        if self.previewing {
            self.preview_again = true;
            return;
        }
        self.previewing = true;
        let current = settings(cx);
        let look = page_look(&current.book);
        let language = rust_i18n::locale().to_string();
        let style = page_style(current, &language);
        let label = tr!("page.chapter", number = 1);
        let title = tr!("reading.sample_title");
        let text = tr!("reading.sample");
        let drawn = services(cx).press.run(move |typesetter| {
            let opening = Opening { label: &label, title: &title };
            let (_, pages) = typesetter.chapter(&style, &opening, &text, &NoImages);
            let page = pages.first()?;
            // Twice the size on screen stays sharp on every display.
            let place = Place { number: 1, folio: Some("1") };
            let scale = PREVIEW * 2.0 / PAGE_WIDTH;
            let image = typesetter.render(Some(page), &style, look, place, scale, &NoImages);
            Some(texture(image))
        });
        cx.spawn(async move |this, cx| {
            let image = drawn.await.flatten();
            let _ = this.update(cx, |this, cx| {
                this.previewing = false;
                if let Some(old) = std::mem::replace(&mut this.preview, image) {
                    cx.drop_image(old, None);
                }
                if std::mem::take(&mut this.preview_again) {
                    this.draw_preview(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn reading(&self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let current = settings(cx).book.clone();
        let papers = [
            (Paper::Ivory, tr!("reading.ivory")),
            (Paper::White, tr!("reading.white")),
            (Paper::Sepia, tr!("reading.sepia")),
            (Paper::Slate, tr!("reading.slate")),
        ];
        let margins = [
            (Margins::Narrow, tr!("reading.narrow")),
            (Margins::Normal, tr!("reading.normal")),
            (Margins::Wide, tr!("reading.wide")),
        ];
        let paragraphs = [
            (ParagraphStyle::Indented, tr!("reading.indented")),
            (ParagraphStyle::Spaced, tr!("reading.spaced")),
        ];
        let turns = [
            (PageTurn::Curl, tr!("reading.curl")),
            (PageTurn::Flat, tr!("reading.flat")),
            (PageTurn::Instant, tr!("reading.instant")),
        ];
        let speeds = [
            (TurnSpeed::Slow, tr!("reading.slow")),
            (TurnSpeed::Normal, tr!("reading.normal")),
            (TurnSpeed::Fast, tr!("reading.fast")),
        ];
        let preview = div()
            .w(px(PREVIEW))
            .h(px(PREVIEW * PAGE_HEIGHT / PAGE_WIDTH))
            .mx_auto()
            .rounded(px(3.0))
            .overflow_hidden()
            .shadow_xl()
            .when_some(self.preview.clone(), |this, image| this.child(img(image).size_full()));
        let text =
            Section::new(tr!("reading.text"))
                .child(Row::new(tr!("reading.font")).child(
                    div().w(px(220.0)).child(Dropdown::new(&self.font, tr!("reading.font"))),
                ))
                .child(Row::new(tr!("reading.size")).child(stepper(
                    "size",
                    tr!("reading.size"),
                    current.font_size.to_string(),
                    (current.font_size, 1, 12, 26),
                    |value, cx| change(cx, |settings| settings.book.font_size = value),
                )))
                .child(Row::new(tr!("reading.line_height")).child(stepper(
                    "line-height",
                    tr!("reading.line_height"),
                    format!("{:.2}", current.line_height as f32 / 100.0),
                    (current.line_height, 5, 120, 220),
                    |value, cx| change(cx, |settings| settings.book.line_height = value),
                )))
                .child(Row::new(tr!("reading.paragraphs")).child(pick(
                    "paragraphs",
                    paragraphs,
                    current.paragraph_style,
                    |value, cx| change(cx, |settings| settings.book.paragraph_style = value),
                )))
                .child(Row::new(tr!("reading.justify")).child(Toggle::new(
                    "justify",
                    tr!("reading.justify"),
                    current.justify,
                    |value, _, cx| change(cx, |settings| settings.book.justify = value),
                )))
                .child(Row::new(tr!("reading.hyphenate")).child(Toggle::new(
                    "hyphenate",
                    tr!("reading.hyphenate"),
                    current.hyphenate,
                    |value, _, cx| change(cx, |settings| settings.book.hyphenate = value),
                )))
                .child(Row::new(tr!("reading.drop_caps")).child(Toggle::new(
                    "drop-caps",
                    tr!("reading.drop_caps"),
                    current.drop_caps,
                    |value, _, cx| change(cx, |settings| settings.book.drop_caps = value),
                )));
        let readers = [
            (Reader::Book, tr!("reading.book")),
            (Reader::Scroll, tr!("reading.scroll")),
            (Reader::Full, tr!("reading.full")),
        ];
        let reader = Section::new(tr!("reading.reader"))
            .child(Row::new(tr!("reading.view")).hint(tr!("reading.view_hint")).child(pick(
                "reader",
                readers,
                current.reader,
                |value, cx| change(cx, |settings| settings.book.reader = value),
            )))
            .when(current.reader == Reader::Scroll, |this| {
                this.child(Row::new(tr!("reading.scroll_size")).child(stepper(
                    "scroll-size",
                    tr!("reading.scroll_size"),
                    current.scroll_size.to_string(),
                    (current.scroll_size, 2, 16, 48),
                    |value, cx| change(cx, |settings| settings.book.scroll_size = value),
                )))
            })
            .when(current.reader == Reader::Full, |this| {
                this.child(Row::new(tr!("reading.full_size")).child(stepper(
                    "full-size",
                    tr!("reading.full_size"),
                    current.full_size.to_string(),
                    (current.full_size, 2, 16, 60),
                    |value, cx| change(cx, |settings| settings.book.full_size = value),
                )))
            });
        let page = Section::new(tr!("reading.page"))
            .child(Row::new(tr!("reading.paper")).child(pick(
                "paper",
                papers,
                current.paper,
                |value, cx| change(cx, |settings| settings.book.paper = value),
            )))
            .child(Row::new(tr!("reading.texture")).hint(tr!("reading.texture_hint")).child(
                Toggle::new(
                    "texture",
                    tr!("reading.texture"),
                    current.paper_texture,
                    |value, _, cx| change(cx, |settings| settings.book.paper_texture = value),
                ),
            ))
            .child(Row::new(tr!("reading.margins")).child(pick(
                "margins",
                margins,
                current.margins,
                |value, cx| change(cx, |settings| settings.book.margins = value),
            )));
        let turning = Section::new(tr!("reading.turning"))
            .child(Row::new(tr!("reading.effect")).child(pick(
                "effect",
                turns,
                current.page_turn,
                |value, cx| change(cx, |settings| settings.book.page_turn = value),
            )))
            .when(current.page_turn != PageTurn::Instant, |this| {
                this.child(Row::new(tr!("reading.speed")).child(pick(
                    "speed",
                    speeds,
                    current.turn_speed,
                    |value, cx| change(cx, |settings| settings.book.turn_speed = value),
                )))
            })
            .child(Row::new(tr!("reading.follow")).hint(tr!("reading.follow_hint")).child(
                Toggle::new(
                    "follow",
                    tr!("reading.follow"),
                    current.follow_writing,
                    |value, _, cx| change(cx, |settings| settings.book.follow_writing = value),
                ),
            ));
        v_flex()
            .gap_6()
            .child(preview)
            .child(reader)
            .child(text)
            .child(page)
            .child(turning)
            .into_any_element()
    }
}
