//! The author's settings: applied at once, saved shortly after.

use std::time::Duration;

use bookmark_core::{
    book::{BookDetails, Division},
    settings::{self as core, Settings},
};
use bookmark_typeset::{
    BookFont, Color, Format, Margins, PAGE_HEIGHT, PAGE_WIDTH, PageLook, PageStyle,
};
use bookmark_ui::{
    motion,
    theme::{self, Accent, Look, Scheme},
};
use gpui::{App, Global, Pixels, SharedString, Size, Task, WindowAppearance};

use crate::{i18n, services::services};

pub struct Preferences {
    settings: Settings,
    saving: Option<Task<()>>,
}

impl Global for Preferences {}

/// Loads the settings and applies them.
pub fn install(cx: &mut App) {
    let settings = services(cx).settings.load().unwrap_or_else(|error| {
        tracing::error!(%error, "the settings could not be read");
        Settings::default()
    });
    cx.set_global(Preferences { settings, saving: None });
    apply(cx);
}

pub fn settings(cx: &App) -> &Settings {
    &cx.global::<Preferences>().settings
}

pub fn change(cx: &mut App, edit: impl FnOnce(&mut Settings)) {
    let mut settings = settings(cx).clone();
    edit(&mut settings);
    let settings = settings.normalized();
    if settings == *self::settings(cx) {
        return;
    }
    let executor = cx.background_executor().clone();
    let store = services(cx).settings.clone();
    let copy = settings.clone();
    let saving = cx.background_executor().spawn(async move {
        executor.timer(Duration::from_millis(300)).await;
        if let Err(error) = store.save(&copy) {
            tracing::error!(%error, "the settings could not be saved");
        }
    });
    let looks_changed = {
        let before = self::settings(cx);
        before.appearance != settings.appearance
            || before.general.language != settings.general.language
    };
    cx.set_global(Preferences { settings, saving: Some(saving) });
    if looks_changed {
        apply(cx);
    }
}

/// Writes at once what is still waiting.
pub fn flush(cx: &mut App) {
    let preferences = cx.global_mut::<Preferences>();
    if preferences.saving.take().is_some() {
        let settings = preferences.settings.clone();
        if let Err(error) = services(cx).settings.save(&settings) {
            tracing::error!(%error, "the settings could not be saved");
        }
    }
}

/// Applies language, colours and motion. Called again when Windows changes its theme.
pub fn apply(cx: &mut App) {
    let settings = settings(cx).clone();
    i18n::apply(&settings.general.language);
    let light =
        matches!(cx.window_appearance(), WindowAppearance::Light | WindowAppearance::VibrantLight);
    let look = Look {
        scheme: match settings.appearance.theme {
            core::Theme::Graphite => Scheme::Graphite,
            core::Theme::Midnight => Scheme::Midnight,
            core::Theme::Light => Scheme::Light,
            core::Theme::System if light => Scheme::Light,
            core::Theme::System => Scheme::Graphite,
        },
        accent: accent(settings.appearance.accent),
        scale: settings.appearance.interface_scale as f32 / 100.0,
        font: SharedString::new_static("Inter"),
    };
    theme::apply(&look, cx);
    motion::reduce(settings.appearance.reduce_motion, cx);
}

pub fn accent(accent: core::Accent) -> Accent {
    match accent {
        core::Accent::Neutral => Accent::Neutral,
        core::Accent::Blue => Accent::Blue,
        core::Accent::Green => Accent::Green,
        core::Accent::Amber => Accent::Amber,
        core::Accent::Rose => Accent::Rose,
        core::Accent::Violet => Accent::Violet,
    }
}

/// Typography of a book written in `language`.
pub fn page_style(settings: &Settings, language: &str) -> PageStyle {
    let book = &settings.book;
    PageStyle {
        format: Format::Page,
        font: BookFont::from_key(&book.font),
        font_size: book.font_size as f32,
        line_height: book.line_height as f32 / 100.0,
        margins: match book.margins {
            core::Margins::Normal => Margins::Normal,
            core::Margins::Narrow => Margins::Narrow,
            core::Margins::Wide => Margins::Wide,
        },
        justify: book.justify,
        hyphenate: book.hyphenate.then(|| language.to_owned()),
        indent: book.paragraph_style == core::ParagraphStyle::Indented,
        drop_caps: book.drop_caps,
    }
}

/// The author's page settings, for one book. Verse has its own rules: a line ends where the
/// poet ends it, and a blank line separates stanzas.
pub fn book_style(settings: &Settings, details: &BookDetails) -> PageStyle {
    let style = page_style(settings, &details.language);
    if details.division == Division::Poem {
        PageStyle { justify: false, hyphenate: None, indent: false, drop_caps: false, ..style }
    } else {
        style
    }
}

/// The same book in one column, on paper this wide. The margins of the pages become a limit to
/// the length of its lines: beyond, the eye no longer finds the next one.
pub fn scroll_style(settings: &Settings, details: &BookDetails, paper: f32) -> PageStyle {
    let size = settings.book.scroll_size as f32;
    let style = PageStyle { font_size: size, ..book_style(settings, details) };
    let width = (paper - 112.0).min(style.longest_line()).max(280.0).floor();
    PageStyle { format: Format::Scroll { width }, ..style }
}

/// The same book on two pages that fill this room together. The size of the text is that on
/// the screen, whatever the size of the pages.
pub fn full_style(settings: &Settings, details: &BookDetails, room: Size<Pixels>) -> PageStyle {
    let (width, height) = (f32::from(room.width) / 2.0, f32::from(room.height));
    // A page is never narrower nor lower than that of a book: what is printed on it is made
    // for that size.
    let unit = (width / PAGE_WIDTH).min(height / PAGE_HEIGHT).max(0.1);
    PageStyle {
        format: Format::Sheet { width: width / unit, height: height / unit },
        font_size: settings.book.full_size as f32 / unit,
        ..book_style(settings, details)
    }
}

pub fn page_look(book: &core::BookSettings) -> PageLook {
    let (paper, ink) = match book.paper {
        core::Paper::Ivory => (Color(246, 241, 230), Color(43, 38, 34)),
        core::Paper::White => (Color(253, 253, 252), Color(29, 29, 31)),
        core::Paper::Sepia => (Color(236, 220, 192), Color(66, 49, 33)),
        core::Paper::Slate => (Color(42, 42, 44), Color(217, 214, 207)),
    };
    PageLook { paper, ink, textured: book.paper_texture }
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::*;

    #[test]
    fn verse_is_not_set_like_prose() {
        let settings = Settings::default();
        let mut details = BookDetails { language: "fr".into(), ..Default::default() };
        let prose = book_style(&settings, &details);
        assert!(prose.indent && prose.justify && prose.hyphenate.as_deref() == Some("fr"));
        details.division = Division::Poem;
        let verse = book_style(&settings, &details);
        assert!(!verse.indent && !verse.justify && !verse.drop_caps && verse.hyphenate.is_none());
        assert_eq!(verse.font_size, prose.font_size);
    }

    #[test]
    fn scrolling_lines_fill_the_window_up_to_a_readable_length() {
        let mut settings = Settings::default();
        let details = BookDetails::default();
        let width =
            |settings: &Settings, paper| match scroll_style(settings, &details, paper).format {
                Format::Scroll { width } => width,
                _ => unreachable!(),
            };
        assert_eq!(width(&settings, 900.0), 788.0);
        assert_eq!(width(&settings, 2400.0), 960.0);
        assert_eq!(width(&settings, 200.0), 280.0);
        settings.book.margins = core::Margins::Narrow;
        assert_eq!(width(&settings, 2400.0), 2288.0);
        assert!(scroll_style(&settings, &details, 900.0).font_size > 20.0);
    }

    #[test]
    fn pages_as_large_as_the_screen_have_its_shape_and_the_text_its_size() {
        let settings = Settings::default();
        let details = BookDetails::default();
        for (width, height) in [(1920.0, 1080.0), (3440.0, 1440.0), (1080.0, 1920.0)] {
            let style = full_style(&settings, &details, gpui::size(px(width), px(height)));
            let (page_width, page_height) = style.page_size();
            let unit = height / page_height;
            assert!((page_width * unit - width / 2.0).abs() < 0.01);
            assert!(page_width >= PAGE_WIDTH - 0.01 && page_height >= PAGE_HEIGHT - 0.01);
            assert!((style.font_size * unit - settings.book.full_size as f32).abs() < 0.01);
            let text = style.text_area(bookmark_typeset::Side::Left);
            assert!(text.width <= style.longest_line() + 0.01);
            assert!(text.x >= 48.0 && text.x + text.width <= page_width - 48.0);
        }
    }
}
