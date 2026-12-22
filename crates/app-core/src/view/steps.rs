use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Left,
    Right,
    Up,
    Down,
}

// Each row is the range of the cards it holds; a shorter row ends the move on its last card.
pub fn neighbour_in_rows(rows: &[Range<usize>], index: usize, step: Step) -> usize {
    let last = rows.last().map_or(0, |cards| cards.end - 1);
    let row = rows.iter().position(|cards| cards.contains(&index));
    let target = match step {
        Step::Left => return index.saturating_sub(1),
        Step::Right => return last.min(index + 1),
        Step::Up => row.and_then(|row| row.checked_sub(1)),
        Step::Down => row.map(|row| row + 1),
    };
    match (row, target.and_then(|target| rows.get(target))) {
        (Some(row), Some(target)) => (target.start + index - rows[row].start).min(target.end - 1),
        _ => index,
    }
}
