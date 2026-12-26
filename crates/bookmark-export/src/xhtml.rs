//! Pieces of XHTML.

use std::fmt::Write as _;

use bookmark_typeset::{Block, BlockKind, Text};

/// Text that is safe inside an element or an attribute.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // XML has no way to write these.
            c if c.is_control() && !matches!(c, '\n' | '\t') => {}
            '\u{fffe}' | '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

/// A whole document.
pub fn document(language: &str, title: &str, body: &str) -> String {
    let (language, title) = (escape(language), escape(title));
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n\
         <html xmlns=\"http://www.w3.org/1999/xhtml\" \
         xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{language}\" xml:lang=\"{language}\">\n\
         <head>\n<meta charset=\"UTF-8\"/>\n<title>{title}</title>\n\
         <link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/>\n</head>\n{body}\n</html>\n"
    )
}

/// The text of a chapter. `picture` gives the file of a picture, if there is one.
pub fn blocks(blocks: &[Block], picture: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    // Only a paragraph that follows another one is indented.
    let mut follows = false;
    for block in blocks {
        let _ = match &block.kind {
            BlockKind::Paragraph(text) if follows => writeln!(out, "<p>{}</p>", inline(text)),
            BlockKind::Paragraph(text) => writeln!(out, "<p class=\"first\">{}</p>", inline(text)),
            BlockKind::Heading(text) => writeln!(out, "<h2>{}</h2>", inline(text)),
            BlockKind::Quote(text) => {
                writeln!(out, "<blockquote><p class=\"first\">{}</p></blockquote>", inline(text))
            }
            BlockKind::Break => writeln!(out, "<hr/>"),
            BlockKind::Image { id, caption } => match picture(id) {
                Some(file) => figure(&mut out, &file, caption),
                None => Ok(()),
            },
        };
        follows = matches!(block.kind, BlockKind::Paragraph(_));
    }
    out
}

fn figure(out: &mut String, file: &str, caption: &str) -> std::fmt::Result {
    let caption = escape(caption);
    write!(out, "<figure><img src=\"{file}\" alt=\"{caption}\"/>")?;
    if !caption.is_empty() {
        write!(out, "<figcaption>{caption}</figcaption>")?;
    }
    writeln!(out, "</figure>")
}

fn inline(text: &Text) -> String {
    let mut out = String::new();
    for run in &text.runs {
        // The pages keep the line breaks of the manuscript, verse depends on them.
        let words = escape(&text.plain[run.range.clone()]).replace('\n', "<br/>");
        let (open, close) = match (run.bold, run.italic) {
            (false, false) => ("", ""),
            (true, false) => ("<strong>", "</strong>"),
            (false, true) => ("<em>", "</em>"),
            (true, true) => ("<strong><em>", "</em></strong>"),
        };
        let _ = write!(out, "{open}{words}{close}");
    }
    out
}

#[cfg(test)]
mod tests {
    use bookmark_typeset::parse;

    use super::*;

    fn html(source: &str) -> String {
        blocks(&parse(source), |id| (id == "a").then(|| "images/a.jpg".into()))
    }

    #[test]
    fn prose_becomes_xhtml() {
        assert_eq!(
            html("Tom & *Ada*\n\n**No** <b>.\n\n***\n\nThen."),
            "<p class=\"first\">Tom &amp; <em>Ada</em></p>\n<p><strong>No</strong> &lt;b&gt;.</p>\n\
             <hr/>\n<p class=\"first\">Then.</p>\n"
        );
        assert_eq!(html("One\nTwo"), "<p class=\"first\">One<br/>Two</p>\n");
        assert_eq!(
            html("# Dusk\n> *Go*"),
            "<h2>Dusk</h2>\n<blockquote><p class=\"first\"><em>Go</em></p></blockquote>\n"
        );
    }

    #[test]
    fn a_lost_picture_leaves_no_hole() {
        assert_eq!(
            html("![\"A\" lamp](image:a)\n\n![](image:b)"),
            "<figure><img src=\"images/a.jpg\" alt=\"&quot;A&quot; lamp\"/>\
             <figcaption>&quot;A&quot; lamp</figcaption></figure>\n"
        );
    }

    #[test]
    fn characters_that_xml_refuses_are_dropped() {
        assert_eq!(escape("a\u{8}b\u{ffff}\n\"é\""), "ab\n&quot;é&quot;");
    }
}
