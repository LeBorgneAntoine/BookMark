//! Chooses line breaks for a whole paragraph at once, after Knuth and Plass.
//!
//! Filling each line greedily leaves wide gaps in narrow justified columns. Weighing
//! all the breaks together spreads the space evenly.

use std::ops::Range;

/// A piece of text that cannot be broken.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub width: f32,
    /// Trailing space, dropped at the end of a line.
    pub space: f32,
    pub after: Break,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Break {
    Allowed,
    /// Breaking here adds a hyphen of this width.
    Hyphen(f32),
    Forced,
}

pub struct Measure<'a> {
    pub width: f32,
    /// Width taken away from the first lines: an indent, or a drop cap.
    pub reductions: &'a [f32],
}

impl Measure<'_> {
    pub fn line(&self, index: usize) -> f32 {
        self.width - self.reductions.get(index).copied().unwrap_or(0.0)
    }
}

const STRETCH: f32 = 0.55;
const SHRINK: f32 = 0.28;
const HYPHEN_COST: f64 = 900.0;

#[derive(Clone, Copy)]
struct Node {
    cost: f64,
    previous: usize,
    hyphenated: bool,
}

/// Returns the range of pieces of every line.
pub fn break_lines(pieces: &[Piece], measure: &Measure<'_>) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (index, piece) in pieces.iter().enumerate() {
        if piece.after == Break::Forced || index + 1 == pieces.len() {
            let reductions = measure.reductions.get(lines.len()..).unwrap_or_default();
            let rest = Measure { width: measure.width, reductions };
            for line in break_paragraph(&pieces[start..=index], &rest) {
                lines.push(start + line.start..start + line.end);
            }
            start = index + 1;
        }
    }
    lines
}

fn break_paragraph(pieces: &[Piece], measure: &Measure<'_>) -> Vec<Range<usize>> {
    // Only the first lines differ in width, so further line numbers share one state.
    let levels = measure.reductions.len() + 1;
    let count = pieces.len();
    let mut nodes: Vec<Vec<Option<Node>>> = vec![vec![None; levels]; count + 1];
    nodes[0][0] = Some(Node { cost: 0.0, previous: 0, hyphenated: false });

    for end in 1..=count {
        let last = end == count;
        let (mut width, mut spaces) = (0.0, 0.0);
        for start in (0..end).rev() {
            let piece = pieces[start];
            if start + 1 < end {
                width += piece.space;
                spaces += piece.space;
            }
            width += piece.width;
            let hyphen = match pieces[end - 1].after {
                Break::Hyphen(width) if !last => Some(width),
                _ => None,
            };
            let natural = width + hyphen.unwrap_or(0.0);
            let too_wide = natural - spaces * SHRINK > measure.width;
            for level in 0..levels {
                let Some(node) = nodes[start][level] else { continue };
                let alone = start + 1 == end;
                let Some(badness) = badness(measure.line(level), natural, spaces, last, alone)
                else {
                    continue;
                };
                let mut cost = node.cost + badness;
                if hyphen.is_some() {
                    cost += HYPHEN_COST * if node.hyphenated { 4.0 } else { 1.0 };
                }
                let slot = &mut nodes[end][(level + 1).min(levels - 1)];
                if slot.is_none_or(|best| cost < best.cost) {
                    let previous = start * levels + level;
                    *slot = Some(Node { cost, previous, hyphenated: hyphen.is_some() });
                }
            }
            if too_wide {
                break;
            }
        }
    }

    let mut lines = Vec::new();
    let best = (0..levels)
        .filter_map(|level| nodes[count][level].map(|node| (level, node.cost)))
        .min_by(|a, b| a.1.total_cmp(&b.1));
    let (mut end, mut level) = (count, best.map_or(0, |(level, _)| level));
    while end > 0 {
        let Some(node) = nodes[end][level] else { break };
        let start = node.previous / levels;
        lines.push(start..end);
        (end, level) = (start, node.previous % levels);
    }
    lines.reverse();
    lines
}

/// How ugly a line is, or `None` when the text does not fit.
fn badness(measure: f32, width: f32, spaces: f32, last: bool, alone: bool) -> Option<f64> {
    let slack = measure - width;
    if slack < 0.0 {
        let ratio = -slack / (spaces * SHRINK).max(0.01);
        return match (ratio <= 1.0, alone) {
            (true, _) => Some((1.0 + 100.0 * f64::from(ratio).powi(3)).powi(2)),
            // One piece wider than the line has to go somewhere.
            (false, true) => Some(1e12),
            (false, false) => None,
        };
    }
    if last {
        return Some(1.0);
    }
    let ratio = f64::from(slack / (spaces * STRETCH).max(measure * 0.02));
    Some((1.0 + 100.0 * ratio.min(30.0).powi(3)).powi(2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(widths: &[f32]) -> Vec<Piece> {
        widths.iter().map(|w| Piece { width: *w, space: 10.0, after: Break::Allowed }).collect()
    }

    fn measure(width: f32) -> Measure<'static> {
        Measure { width, reductions: &[] }
    }

    #[test]
    fn every_piece_lands_on_exactly_one_line() {
        let pieces = words(&[30.0, 50.0, 20.0, 80.0, 10.0, 60.0, 40.0, 25.0]);
        let lines = break_lines(&pieces, &measure(120.0));
        assert_eq!(lines.first().unwrap().start, 0);
        assert_eq!(lines.last().unwrap().end, pieces.len());
        assert!(lines.windows(2).all(|pair| pair[0].end == pair[1].start));
    }

    #[test]
    fn avoids_a_very_loose_line_that_greedy_filling_would_leave() {
        // Greedy: [40 40] [10 90] is fine, but [40 40 10] then [90] leaves 90 alone early.
        let pieces = words(&[40.0, 40.0, 10.0, 90.0, 100.0]);
        assert_eq!(break_lines(&pieces, &measure(112.0)), [0..2, 2..4, 4..5]);
    }

    #[test]
    fn forced_breaks_and_oversized_pieces_are_respected() {
        let mut pieces = words(&[20.0, 20.0, 500.0, 20.0]);
        pieces[0].after = Break::Forced;
        assert_eq!(break_lines(&pieces, &measure(100.0)), [0..1, 1..2, 2..3, 3..4]);
    }

    #[test]
    fn first_lines_can_be_shorter() {
        let pieces = words(&[40.0; 6]);
        let measure = Measure { width: 145.0, reductions: &[100.0] };
        assert_eq!(break_lines(&pieces, &measure)[0], 0..1);
    }

    #[test]
    fn nothing_gives_nothing() {
        assert!(break_lines(&[], &measure(10.0)).is_empty());
    }
}
