//! Plain text, in whatever way it was encoded.

use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};

/// The text of a file, or `None` when it is something else.
pub fn decode(bytes: &[u8]) -> Option<String> {
    // Word processors have their own reader, or none: this one has too many codes in it.
    if bytes.starts_with(br"{\rtf") {
        return None;
    }
    let marked = Encoding::for_bom(bytes).map(|(encoding, _)| encoding);
    if marked.is_none() && bytes.iter().any(|byte| is_binary(*byte)) {
        return None;
    }
    let encoding = marked.unwrap_or(match str::from_utf8(bytes) {
        Ok(_) => UTF_8,
        // What older Windows programs write.
        Err(_) => WINDOWS_1252,
    });
    Some(encoding.decode(bytes).0.into_owned())
}

/// Bytes that no text has, whatever its language.
fn is_binary(byte: u8) -> bool {
    byte < 0x20 && !matches!(byte, b'\t' | b'\n' | b'\r' | 0x0C | 0x1B)
}

/// Removes what only takes room: spaces at the ends of lines, and more than one empty line.
pub fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut empty = 0;
    for line in text.lines().map(str::trim_end) {
        empty = if line.is_empty() { empty + 1 } else { 0 };
        if empty < 2 {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.trim_matches(['\n', '\u{feff}']).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_encodings_found_on_windows() {
        let wide: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain("L’été".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        assert_eq!(decode(&wide).unwrap(), "L’été");
        assert_eq!(decode("L’été".as_bytes()).unwrap(), "L’été");
        assert_eq!(decode(b"\xEF\xBB\xBFMarked").unwrap(), "Marked");
        assert_eq!(decode(b"L\x92\xE9t\xE9").unwrap(), "L’été");
    }

    #[test]
    fn does_not_take_a_program_for_a_text() {
        assert_eq!(decode(b"MZ\x90\x00\x03"), None);
        assert_eq!(decode(br"{\rtf1\ansi Hello}"), None);
    }

    #[test]
    fn tidies_what_takes_room() {
        assert_eq!(tidy("\r\n\n  One  \r\n\n\n\nTwo\n\n"), "  One\n\nTwo");
        assert_eq!(tidy(" \n\t\n"), "");
    }
}
