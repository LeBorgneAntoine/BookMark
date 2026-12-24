//! The author's settings: applied at once, saved shortly after.

use std::time::Duration;

use bookmark_core::{
    book::{BookDetails, Division},
    settings::{self as core, Settings},
};
use bookmark_typeset::{BookFont, Color, Margins, PageLook, PageStyle};
use bookmark_ui::{
    motion,
    theme::{self, Accent, Look, Scheme},
};
use gpui::{App, Global, SharedString, Task, WindowAppearance};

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
}
