//! Reads tool arguments while they are still being generated.
//!
//! Prose reaches the application inside a JSON string that takes a minute to
//! complete. [`PartialArgs`] decodes top-level fields as they arrive, which lets
//! the interface show the text being written.

use std::collections::HashMap;

use bookmark_core::{Error, Result};
use serde_json::Value;

/// Reads complete arguments. Small models put real line breaks inside JSON strings, where
/// they are not allowed.
pub fn read(arguments: &str) -> Result<Value> {
    let arguments = if arguments.trim().is_empty() { "{}" } else { arguments };
    serde_json::from_str(arguments)
        .or_else(|error| serde_json::from_str(&with_breaks_escaped(arguments)).map_err(|_| error))
        .map_err(|error| Error::Invalid(format!("arguments are not valid JSON: {error}")))
}

fn with_breaks_escaped(json: &str) -> String {
    let mut text = String::with_capacity(json.len());
    let (mut in_string, mut escaped) = (false, false);
    for c in json.chars() {
        match c {
            '\n' if in_string => text.push_str("\\n"),
            '\t' if in_string => text.push_str("\\t"),
            c if in_string && c.is_control() => {}
            c => text.push(c),
        }
        if c == '"' && !escaped {
            in_string = !in_string;
        }
        escaped = c == '\\' && !escaped;
    }
    text
}

#[derive(Default)]
pub struct PartialArgs {
    fields: HashMap<String, String>,
    key: String,
    state: State,
    escape: Option<String>,
    high_surrogate: Option<u32>,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum State {
    /// Outside any value: waiting for a key.
    #[default]
    Between,
    Key,
    /// After a key: waiting for its value.
    Value,
    Text,
    Scalar,
    /// Inside a nested object or array, which is skipped.
    Nested {
        depth: u32,
        in_string: bool,
        escaped: bool,
    },
}

impl PartialArgs {
    pub fn push(&mut self, fragment: &str) {
        for c in fragment.chars() {
            self.step(c);
        }
    }

    /// What is known so far of a string or scalar field.
    pub fn get(&self, field: &str) -> Option<&str> {
        self.fields.get(field).map(String::as_str)
    }

    fn step(&mut self, c: char) {
        match self.state {
            State::Between => {
                if c == '"' {
                    self.key.clear();
                    self.state = State::Key;
                }
            }
            State::Key => match self.decode(c) {
                Decoded::Char(c) => self.key.push(c),
                Decoded::End => self.state = State::Value,
                Decoded::Pending => {}
            },
            State::Value => match c {
                ':' => {}
                c if c.is_whitespace() => {}
                '"' => {
                    self.fields.insert(self.key.clone(), String::new());
                    self.state = State::Text;
                }
                '{' | '[' => {
                    self.state = State::Nested { depth: 1, in_string: false, escaped: false };
                }
                c => {
                    self.fields.insert(self.key.clone(), c.to_string());
                    self.state = State::Scalar;
                }
            },
            State::Text => match self.decode(c) {
                Decoded::Char(c) => self.append(c),
                Decoded::End => self.state = State::Between,
                Decoded::Pending => {}
            },
            State::Scalar => {
                if c == ',' || c == '}' || c.is_whitespace() {
                    self.state = State::Between;
                } else {
                    self.append(c);
                }
            }
            State::Nested { depth, in_string, escaped } => {
                self.state = nested(c, depth, in_string, escaped);
            }
        }
    }

    fn append(&mut self, c: char) {
        if let Some(value) = self.fields.get_mut(&self.key) {
            value.push(c);
        }
    }

    fn decode(&mut self, c: char) -> Decoded {
        let Some(mut escape) = self.escape.take() else {
            return match c {
                '"' => Decoded::End,
                '\\' => {
                    self.escape = Some(String::new());
                    Decoded::Pending
                }
                c => Decoded::Char(c),
            };
        };
        if escape.is_empty() && c != 'u' {
            return Decoded::Char(match c {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                'b' => '\u{8}',
                'f' => '\u{c}',
                other => other,
            });
        }
        escape.push(c);
        if escape.len() < 5 {
            self.escape = Some(escape);
            return Decoded::Pending;
        }
        let unit = u32::from_str_radix(&escape[1..], 16).unwrap_or(0xFFFD);
        match (self.high_surrogate.take(), unit) {
            (_, 0xD800..=0xDBFF) => {
                self.high_surrogate = Some(unit);
                Decoded::Pending
            }
            (Some(high), 0xDC00..=0xDFFF) => {
                let code = 0x10000 + ((high - 0xD800) << 10) + (unit - 0xDC00);
                Decoded::Char(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER))
            }
            _ => Decoded::Char(char::from_u32(unit).unwrap_or(char::REPLACEMENT_CHARACTER)),
        }
    }
}

enum Decoded {
    Char(char),
    End,
    Pending,
}

fn nested(c: char, depth: u32, in_string: bool, escaped: bool) -> State {
    let (mut depth, mut in_string) = (depth, in_string);
    if in_string {
        if escaped {
            return State::Nested { depth, in_string, escaped: false };
        }
        match c {
            '\\' => return State::Nested { depth, in_string, escaped: true },
            '"' => in_string = false,
            _ => {}
        }
    } else {
        match c {
            '"' => in_string = true,
            '{' | '[' => depth += 1,
            '}' | ']' => depth -= 1,
            _ => {}
        }
    }
    if depth == 0 { State::Between } else { State::Nested { depth, in_string, escaped: false } }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn decodes_like_a_real_parser_whatever_the_fragments() {
        let value = json!({
            "chapter": 12,
            "tags": ["a\"]", {"content": "decoy"}],
            "content": "« Où ? »\n\t\"Là\\bas\" 🕯",
            "last": true,
        });
        let plain = value.to_string();
        let ascii: String = plain
            .chars()
            .map(|c| {
                if c.is_ascii() {
                    c.to_string()
                } else {
                    c.encode_utf16(&mut [0; 2]).iter().map(|u| format!("\\u{u:04x}")).collect()
                }
            })
            .collect();
        for source in [plain, ascii] {
            for size in [1, 2, 3, 7, 1000] {
                let mut args = PartialArgs::default();
                let chars: Vec<char> = source.chars().collect();
                for chunk in chars.chunks(size) {
                    args.push(&chunk.iter().collect::<String>());
                }
                assert_eq!(args.get("content"), value["content"].as_str());
                assert_eq!(args.get("chapter"), Some("12"));
                assert_eq!(args.get("last"), Some("true"));
                assert_eq!(args.get("tags"), None);
            }
        }
    }

    #[test]
    fn real_line_breaks_in_a_text_are_accepted() {
        let value = read("{\n\"content\": \"One.\r\n\n\\\"Two\\\"\tthree\"\n}").unwrap();
        assert_eq!(value["content"], "One.\n\n\"Two\"\tthree");
        assert_eq!(read(" ").unwrap(), json!({}));
        assert!(read("{\"content\": \"One").is_err());
    }

    #[test]
    fn exposes_unfinished_text() {
        let mut args = PartialArgs::default();
        args.push(r#"{"chapter": 2, "content": "Once upon\"#);
        assert_eq!(args.get("content"), Some("Once upon"));
        args.push("n a time");
        assert_eq!(args.get("content"), Some("Once upon\n a time"));
    }
}
