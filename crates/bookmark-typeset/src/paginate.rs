//! Distributes lines over pages.

use crate::page::Placed;

/// Fills pages of the given height. A page ends early rather than separate lines that
/// belong together, unless nothing else would fit.
pub(crate) fn paginate(lines: Vec<Placed>, height: f32) -> Vec<Vec<Placed>> {
    let mut pages = Vec::new();
    let rest = lines.into_iter();
    let mut page: Vec<Placed> = Vec::new();
    let mut y = 0.0;
    for line in rest {
        let space = if page.is_empty() { 0.0 } else { line.line.space_before };
        // Half a unit absorbs rounding.
        if !page.is_empty() && y + space + line.line.height > height + 0.5 {
            let mut moved = vec![line];
            if moved[0].line.glued {
                let keep = page.iter().rposition(|placed| !placed.line.glued).unwrap_or(0);
                if keep > 0 {
                    let mut tail = page.split_off(keep);
                    tail.append(&mut moved);
                    moved = tail;
                }
            }
            pages.push(std::mem::take(&mut page));
            y = 0.0;
            for line in moved {
                place(&mut page, &mut y, line);
            }
        } else {
            place(&mut page, &mut y, line);
        }
    }
    if !page.is_empty() {
        pages.push(page);
    }
    pages
}

fn place(page: &mut Vec<Placed>, y: &mut f32, mut line: Placed) {
    if !page.is_empty() {
        *y += line.line.space_before;
    }
    line.y = *y;
    *y += line.line.height;
    page.push(line);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::page::{Content, Line};

    fn lines(glued: &[bool]) -> Vec<Placed> {
        glued
            .iter()
            .map(|glued| Placed {
                line: Arc::new(Line {
                    height: 10.0,
                    space_before: 0.0,
                    glued: *glued,
                    content: Content::Space,
                }),
                y: 0.0,
                block: None,
                origin: 0,
                entry: None,
            })
            .collect()
    }

    fn sizes(pages: &[Vec<Placed>]) -> Vec<usize> {
        pages.iter().map(Vec::len).collect()
    }

    #[test]
    fn fills_pages_in_order() {
        assert_eq!(sizes(&paginate(lines(&[false; 7]), 30.0)), [3, 3, 1]);
        assert!(paginate(Vec::new(), 30.0).is_empty());
    }

    #[test]
    fn glued_lines_move_together() {
        let glued = [false, false, false, true, true];
        assert_eq!(sizes(&paginate(lines(&glued), 40.0)), [2, 3]);
    }

    #[test]
    fn an_endless_group_is_split_anyway() {
        let mut glued = [true; 9];
        glued[0] = false;
        let pages = paginate(lines(&glued), 40.0);
        assert_eq!(pages.iter().map(Vec::len).sum::<usize>(), 9);
        assert!(pages.iter().all(|page| page.len() <= 4));
    }
}
