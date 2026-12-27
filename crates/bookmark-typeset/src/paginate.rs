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

/// Cuts a text that scrolls into strips that can be drawn one by one. Laid end to end, they
/// show no seam: nothing moves, and strips end between two paragraphs if they can. Each comes
/// with its height.
pub(crate) fn cut(lines: Vec<Placed>, height: f32) -> Vec<(Vec<Placed>, f32)> {
    let mut strips = Vec::new();
    let mut strip: Vec<Placed> = Vec::new();
    let mut y = 0.0;
    for (index, mut line) in lines.into_iter().enumerate() {
        let new_block = strip.last().is_some_and(|last| last.block != line.block);
        if y >= height && (new_block || (y >= height * 2.0 && !line.line.glued)) {
            strips.push((std::mem::take(&mut strip), y));
            y = 0.0;
        }
        if index > 0 {
            y += line.line.space_before;
        }
        line.y = y;
        y += line.line.height;
        strip.push(line);
    }
    if !strip.is_empty() {
        strips.push((strip, y));
    }
    strips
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

    #[test]
    fn strips_follow_each_other_without_a_seam() {
        let mut text = lines(&[false; 12]);
        for (index, line) in text.iter_mut().enumerate() {
            line.block = Some(index / 4);
        }
        let strips = cut(text, 25.0);
        let sizes: Vec<_> = strips.iter().map(|(lines, height)| (lines.len(), *height)).collect();
        assert_eq!(sizes, [(4, 40.0); 3], "cut between paragraphs");
        // A paragraph without end is cut all the same.
        let strips = cut(lines(&[false; 12]), 25.0);
        assert_eq!(strips.len(), 3);
        assert_eq!(strips.iter().map(|(_, height)| height).sum::<f32>(), 120.0);
        assert!(strips.iter().all(|(lines, _)| lines[0].y == 0.0));
    }
}
