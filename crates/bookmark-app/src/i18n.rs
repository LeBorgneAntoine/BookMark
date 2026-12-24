//! Languages of the interface. To add one: a file in `locales/` and a line in [`LANGUAGES`].

use bookmark_core::Error;
use gpui::SharedString;

/// Tag and name, each in its own language.
pub const LANGUAGES: [(&str, &str); 2] = [("en", "English"), ("fr", "Français")];

/// Translated text, ready to be drawn.
#[macro_export]
macro_rules! tr {
    ($($arguments:tt)*) => {
        gpui::SharedString::from(rust_i18n::t!($($arguments)*).into_owned())
    };
}

/// `setting` is a tag, or `system` to follow Windows.
pub fn apply(setting: &str) {
    let tag = if setting == "system" { sys_locale::get_locale() } else { Some(setting.to_owned()) };
    gpui_component::set_locale(supported(tag.as_deref().unwrap_or("en")));
}

pub fn supported(tag: &str) -> &'static str {
    let language = tag.split(['-', '_']).next().unwrap_or(tag);
    LANGUAGES.iter().find(|(tag, _)| *tag == language).map_or("en", |(tag, _)| tag)
}

/// What to tell the author about a failure. Technical details are in the logs.
pub fn describe(error: &Error) -> SharedString {
    tracing::warn!(%error, "reported to the author");
    describe_code(error.code())
}

pub fn describe_code(code: &str) -> SharedString {
    let key = format!("errors.{code}");
    let text = rust_i18n::t!(&key);
    if text.ends_with(&key) { tr!("errors.unknown") } else { text.into_owned().into() }
}

/// A price in dollars, precise enough for very small ones.
pub fn dollars(amount: f64) -> String {
    match amount {
        a if a <= 0.0 => "$0".into(),
        a if a < 0.000_05 => "< $0.0001".into(),
        a if a < 0.01 => format!("${a:.4}"),
        a => format!("${a:.2}"),
    }
}

/// A whole number with thin spaces between thousands, which both languages accept.
pub fn number(value: impl Into<u64>) -> String {
    let digits = value.into().to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push('\u{202f}');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_yaml_ng::Value;

    use super::*;

    fn flatten(prefix: &str, value: &Value, into: &mut BTreeMap<String, String>) {
        match value {
            Value::Mapping(map) => {
                for (key, value) in map {
                    let key = key.as_str().unwrap();
                    let path =
                        if prefix.is_empty() { key.into() } else { format!("{prefix}.{key}") };
                    flatten(&path, value, into);
                }
            }
            Value::String(text) => {
                into.insert(prefix.into(), text.clone());
            }
            other => panic!("{prefix} is {other:?}: quote it"),
        }
    }

    fn texts(language: &str) -> BTreeMap<String, String> {
        let path = format!("{}/locales/{language}.yml", env!("CARGO_MANIFEST_DIR"));
        let source = std::fs::read_to_string(path).unwrap();
        let mut texts = BTreeMap::new();
        let mut source: Value = serde_yaml_ng::from_str(&source).unwrap();
        source.as_mapping_mut().unwrap().remove("_version");
        flatten("", &source, &mut texts);
        texts
    }

    fn placeholders(text: &str) -> Vec<&str> {
        let mut names: Vec<_> =
            text.split("%{").skip(1).map(|rest| rest.split('}').next().unwrap()).collect();
        names.sort_unstable();
        names
    }

    #[test]
    fn every_language_has_the_same_texts_and_placeholders() {
        let english = texts("en");
        for (language, _) in &LANGUAGES[1..] {
            let other = texts(language);
            let missing: Vec<_> = english.keys().filter(|k| !other.contains_key(*k)).collect();
            let extra: Vec<_> = other.keys().filter(|k| !english.contains_key(*k)).collect();
            assert!(missing.is_empty() && extra.is_empty(), "missing {missing:?} extra {extra:?}");
            for (key, text) in &english {
                assert_eq!(placeholders(text), placeholders(&other[key]), "{language} {key}");
            }
        }
    }

    #[test]
    fn every_text_used_in_the_code_exists_and_every_text_is_used() {
        fn sources(folder: &std::path::Path, code: &mut String) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    sources(&path, code);
                } else if !path.ends_with("i18n.rs") {
                    code.push_str(&std::fs::read_to_string(path).unwrap());
                }
            }
        }
        let mut code = String::new();
        sources(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src")), &mut code);
        let code = code.replace("include_str!(", "");
        let english = texts("en");
        for used in code.split("tr!(").skip(1).filter_map(|rest| {
            let rest = rest.trim_start().strip_prefix('"')?;
            Some(&rest[..rest.find('"')?])
        }) {
            assert!(english.contains_key(used), "{used} is not translated");
        }
        // Families of texts looked up from a value.
        let dynamic = ["errors.", "context.kinds.", "form.divisions.", "tools.", "skills."];
        for key in english.keys().filter(|key| !dynamic.iter().any(|d| key.starts_with(d))) {
            assert!(code.contains(&format!("\"{key}\"")), "{key} is never used");
        }
    }

    #[test]
    fn languages_are_recognised() {
        assert_eq!(supported("fr-CA"), "fr");
        assert_eq!(supported("en_US"), "en");
        assert_eq!(supported("de-DE"), "en");
    }

    #[test]
    fn numbers_are_grouped() {
        assert_eq!(number(12u32), "12");
        assert_eq!(number(1234567u32), "1\u{202f}234\u{202f}567");
        assert_eq!(dollars(0.0031), "$0.0031");
        assert_eq!(dollars(0.00001), "< $0.0001");
        assert_eq!(dollars(1.5), "$1.50");
    }
}
