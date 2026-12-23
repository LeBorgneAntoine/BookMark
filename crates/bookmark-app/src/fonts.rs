//! Fonts given to the interface. Pages have their own copy, in the typesetter.

use std::borrow::Cow;

use bookmark_typeset::BookFont;
use gpui::{App, Global, SharedString};

const INTERFACE: &[u8] = include_bytes!("../../../assets/fonts/Inter.ttf");

/// Families of [`BookFont::ALL`], in the same order, as Windows calls them.
struct Families(Vec<SharedString>);

impl Global for Families {}

pub fn install(cx: &mut App) {
    let files = bookmark_typeset::fonts::FILES.iter().copied().chain([INTERFACE]);
    if let Err(error) = cx.text_system().add_fonts(files.map(Cow::Borrowed).collect()) {
        tracing::error!(%error, "the fonts could not be loaded");
    }
    let names = cx.text_system().all_font_names();
    let families = BookFont::ALL.iter().map(|font| resolve(font.family, &names)).collect();
    cx.set_global(Families(families));
}

/// Family to use in the interface for a book font.
pub fn family(font: BookFont, cx: &App) -> SharedString {
    let index = BookFont::ALL.iter().position(|other| *other == font);
    index.and_then(|index| cx.global::<Families>().0.get(index).cloned()).unwrap_or_default()
}

/// Windows adds the optical size to the name of some fonts, such as “Literata 12pt”.
fn resolve(family: &str, names: &[String]) -> SharedString {
    let sized = |name: &&String| {
        name.strip_prefix(family).is_some_and(|rest| rest.starts_with(' ') && rest.ends_with("pt"))
    };
    let found = names.iter().find(|name| *name == family).or_else(|| names.iter().find(sized));
    if found.is_none() {
        tracing::warn!(family, "this font is not available to the interface");
    }
    found.cloned().unwrap_or_else(|| family.to_owned()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optical_sizes_are_recognised() {
        let names = ["Lora", "Literata 12pt", "Literata Book"].map(String::from);
        assert_eq!(resolve("Lora", &names), "Lora");
        assert_eq!(resolve("Literata", &names), "Literata 12pt");
        assert_eq!(resolve("Unknown", &names), "Unknown");
    }
}
