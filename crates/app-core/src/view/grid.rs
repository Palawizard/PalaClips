use std::ops::Range;

use palaclips_engine::library::{Clip, ClipSort};

use crate::view::gallery::{Calendar, GridRow, grid_rows, neighbour};
use crate::view::steps::Step;

pub const INSET: f32 = 20.0;
pub const GAP: f32 = 12.0;
pub const DAY_HEIGHT: f32 = 46.0;
const OVERSCAN: f32 = 300.0;

// The least width of a card, and what is under its picture.
#[derive(Debug, Clone, Copy)]
pub struct CardSize {
    pub least: f32,
    pub body: f32,
}

const GALLERY_CARD: CardSize = CardSize {
    least: 232.0,
    body: 84.0,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardLayout {
    pub columns: usize,
    pub width: f32,
    pub height: f32,
}

impl CardLayout {
    pub fn new(size: CardSize, width: f32) -> Self {
        let inner = (width - 2.0 * INSET).max(size.least);
        let columns = ((inner + GAP) / (size.least + GAP)).floor().max(1.0);
        let width = (inner - GAP * (columns - 1.0)) / columns;
        Self {
            columns: columns as usize,
            width,
            height: (width * 9.0 / 16.0 + size.body).round(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Viewport {
    pub top: f32,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlacedCard {
    pub index: usize,
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlacedDay {
    pub label: String,
    pub count: usize,
    pub y: f32,
}

#[derive(Debug, Clone)]
pub struct Grid {
    layout: CardLayout,
    rows: Vec<GridRow>,
    tops: Vec<f32>,
    height: f32,
}

impl Grid {
    pub fn new(clips: &[Clip], sort: ClipSort, calendar: &Calendar, width: f32) -> Self {
        let layout = CardLayout::new(GALLERY_CARD, width);
        Self::of_rows(layout, grid_rows(clips, layout.columns, sort, calendar))
    }

    pub fn without_days(count: usize, size: CardSize, width: f32) -> Self {
        let layout = CardLayout::new(size, width);
        let starts = (0..count).step_by(layout.columns);
        let rows = starts.map(|start| GridRow::Cards(start..count.min(start + layout.columns)));
        Self::of_rows(layout, rows.collect())
    }

    fn of_rows(layout: CardLayout, rows: Vec<GridRow>) -> Self {
        let titled = matches!(rows.first(), Some(GridRow::Day { .. }));
        let mut bottom = if titled { 0.0 } else { GAP };
        let tops = rows
            .iter()
            .map(|row| {
                let top = bottom;
                bottom += row_height(row, layout);
                top
            })
            .collect();
        Self {
            layout,
            rows,
            tops,
            height: bottom + INSET,
        }
    }

    pub fn layout(&self) -> CardLayout {
        self.layout
    }

    pub fn height(&self) -> f32 {
        self.height
    }

    fn rows_in(&self, view: Viewport) -> Range<usize> {
        let (top, bottom) = (view.top - OVERSCAN, view.top + view.height + OVERSCAN);
        let first = self.tops.partition_point(|row| *row <= top);
        let end = self.tops.partition_point(|row| *row < bottom);
        first.saturating_sub(1)..end
    }

    pub fn cards_in(&self, view: Viewport) -> Vec<PlacedCard> {
        let rows = self.rows_in(view);
        rows.flat_map(|row| self.cards_of(row)).collect()
    }

    // The card with the focus always exists, even out of view: the keyboard would be lost with it.
    pub fn cards_with(&self, focus: usize, view: Viewport) -> Vec<PlacedCard> {
        let mut cards = self.cards_in(view);
        if !cards.iter().any(|card| card.index == focus) {
            cards.extend(self.card(focus));
            cards.sort_by_key(|card| card.index);
        }
        cards
    }

    // The first card in view when the one with the focus is not.
    pub fn tab_stop(&self, cards: &[PlacedCard], focus: usize, view: Viewport) -> usize {
        let (top, bottom) = (view.top, view.top + view.height);
        let mut visible = cards
            .iter()
            .filter(|card| card.y + self.layout.height > top && card.y < bottom);
        let first = visible.clone().next().map(|card| card.index);
        if visible.any(|card| card.index == focus) {
            return focus;
        }
        first.unwrap_or(focus)
    }

    pub fn card(&self, index: usize) -> Option<PlacedCard> {
        let row = self.row_of(index)?;
        self.cards_of(row).find(|card| card.index == index)
    }

    fn cards_of(&self, row: usize) -> impl Iterator<Item = PlacedCard> {
        let cards = match &self.rows[row] {
            GridRow::Cards(cards) => cards.clone(),
            GridRow::Day { .. } => 0..0,
        };
        cards.enumerate().map(move |(column, index)| PlacedCard {
            index,
            x: INSET + column as f32 * (self.layout.width + GAP),
            y: self.tops[row],
        })
    }

    fn row_of(&self, index: usize) -> Option<usize> {
        let mut rows = self.rows.iter();
        rows.position(|row| matches!(row, GridRow::Cards(cards) if cards.contains(&index)))
    }

    pub fn days_in(&self, view: Viewport) -> Vec<PlacedDay> {
        self.rows_in(view)
            .filter_map(|row| match &self.rows[row] {
                GridRow::Day { label, count } => Some(PlacedDay {
                    label: label.clone(),
                    count: *count,
                    y: self.tops[row],
                }),
                GridRow::Cards(_) => None,
            })
            .collect()
    }

    pub fn neighbour(&self, index: usize, step: Step) -> usize {
        neighbour(&self.rows, index, step)
    }

    // The first card of a day is shown with the title of that day.
    pub fn top_showing(&self, index: usize, view: Viewport) -> f32 {
        let Some(row) = self.row_of(index) else {
            return view.top;
        };
        let (first, bottom) = (self.tops[row], self.tops[row] + self.layout.height + GAP);
        let titled = row
            .checked_sub(1)
            .is_some_and(|above| matches!(self.rows[above], GridRow::Day { .. }));
        let top = first - if titled { DAY_HEIGHT } else { GAP };
        if top < view.top {
            top
        } else if bottom > view.top + view.height {
            (bottom - view.height).min(top)
        } else {
            view.top
        }
    }
}

fn row_height(row: &GridRow, layout: CardLayout) -> f32 {
    match row {
        GridRow::Day { .. } => DAY_HEIGHT,
        GridRow::Cards(_) => layout.height + GAP,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;
    use crate::testing::listed_clip;
    use crate::view::time::Zone;

    const NOW: u64 = 1_774_778_400_000;
    const DAY_MS: u64 = 86_400_000;
    const WINDOW: Viewport = Viewport {
        top: 0.0,
        height: 600.0,
    };

    fn grid(count: usize, per_day: usize, sort: ClipSort, width: f32) -> Grid {
        let clips: Vec<Clip> = (0..count)
            .map(|index| {
                let day = (index / per_day) as u64;
                listed_clip(&format!("clip {index}"), NOW - day * DAY_MS)
            })
            .collect();
        let calendar = Calendar {
            language: Language::En,
            zone: Zone::named("UTC"),
            now_ms: NOW,
        };
        Grid::new(&clips, sort, &calendar, width)
    }

    fn at(top: f32) -> Viewport {
        Viewport { top, ..WINDOW }
    }

    #[test]
    fn cards_fill_the_width_and_never_get_narrower_than_the_least() {
        for (width, columns) in [(200.0, 1), (515.0, 1), (516.0, 2), (980.0, 3), (2360.0, 9)] {
            let layout = CardLayout::new(GALLERY_CARD, width);
            assert_eq!(layout.columns, columns, "{width}");
            assert!(layout.width >= GALLERY_CARD.least, "{width}");
            let used = layout.width * columns as f32 + GAP * (columns - 1) as f32;
            assert!((used - (width - 2.0 * INSET).max(GALLERY_CARD.least)).abs() < 0.01);
        }
    }

    #[test]
    fn only_the_cards_near_the_window_exist_among_five_thousand() {
        let grid = grid(5_000, 7, ClipSort::Newest, 980.0);
        let mut seen = vec![false; 5_000];
        let mut top = 0.0;
        while top < grid.height() {
            let cards = grid.cards_in(at(top));
            assert!((1..=24).contains(&cards.len()), "{} at {top}", cards.len());
            for card in cards {
                seen[card.index] = true;
            }
            top += WINDOW.height;
        }
        assert!(seen.into_iter().all(|seen| seen));
    }

    #[test]
    fn everything_in_the_window_is_drawn_at_any_scroll() {
        let grid = grid(60, 7, ClipSort::Newest, 980.0);
        let all = Viewport {
            top: 0.0,
            height: grid.height(),
        };
        let (cards, days) = (grid.cards_in(all), grid.days_in(all));
        assert_eq!((cards.len(), days.len()), (60, 9));
        for top in 0..grid.height() as usize {
            let view = at(top as f32);
            let shown = |y: f32, height: f32| y + height > view.top && y < view.top + view.height;
            let drawn = grid.cards_in(view);
            let mut wanted = cards
                .iter()
                .filter(|card| shown(card.y, grid.layout.height));
            assert!(wanted.all(|card| drawn.contains(card)), "{top}");
            let drawn = grid.days_in(view);
            let mut wanted = days.iter().filter(|day| shown(day.y, DAY_HEIGHT));
            assert!(wanted.all(|day| drawn.contains(day)), "{top}");
        }
    }

    #[test]
    fn a_grid_sorted_by_size_has_no_day() {
        let grid = grid(10, 2, ClipSort::Largest, 980.0);
        assert!(grid.days_in(WINDOW).is_empty());
        let first = &grid.cards_in(WINDOW)[..4];
        assert_eq!(
            first.iter().map(|card| card.y).collect::<Vec<_>>()[..3],
            [GAP; 3]
        );
        assert_eq!(first[0].x, INSET);
        assert_eq!(first[3].y, grid.layout.height + 2.0 * GAP);
    }

    #[test]
    fn a_grid_without_days_places_every_card_of_its_own_size() {
        let size = CardSize {
            least: 200.0,
            body: 58.0,
        };
        let grid = Grid::without_days(7, size, 676.0);
        assert_eq!((grid.layout.columns, grid.layout.width), (3, 204.0));
        assert_eq!(grid.layout.height, (204.0_f32 * 9.0 / 16.0 + 58.0).round());
        let last = grid.card(6).expect("card");
        assert_eq!(
            (last.x, last.y),
            (INSET, GAP + 2.0 * (grid.layout.height + GAP))
        );
        assert_eq!(grid.neighbour(4, Step::Down), 6);
    }

    #[test]
    fn the_card_reached_with_the_keyboard_is_whole_in_the_window() {
        let grid = grid(200, 7, ClipSort::Newest, 980.0);
        let all = Viewport {
            top: 0.0,
            height: grid.height(),
        };
        let cards = grid.cards_in(all);
        let mut view = WINDOW;
        for index in (0..200).chain((0..200).rev()).chain([150, 3, 199, 0]) {
            view.top = grid.top_showing(index, view);
            let y = cards[index].y;
            assert!(y >= view.top, "{index}");
            assert!(y + grid.layout.height <= view.top + view.height, "{index}");
            assert_eq!(grid.top_showing(index, view), view.top, "{index}");
        }
        assert_eq!(view.top, 0.0, "the first day is shown with its title");
        assert_eq!(grid.top_showing(200, at(50.0)), 50.0);
        assert_eq!(grid.card(150).as_ref(), Some(&cards[150]));
        assert_eq!(grid.card(200), None);
    }

    #[test]
    fn a_card_taller_than_the_window_is_shown_from_its_top() {
        let grid = grid(20, 20, ClipSort::Name, 980.0);
        let low = Viewport {
            top: 0.0,
            height: 100.0,
        };
        let top = grid.top_showing(3, low);
        assert_eq!(top, grid.layout.height + GAP);
    }

    #[test]
    fn an_empty_gallery_has_nothing_to_draw() {
        let grid = grid(0, 1, ClipSort::Newest, 980.0);
        assert!(grid.cards_in(WINDOW).is_empty() && grid.days_in(WINDOW).is_empty());
        assert_eq!(grid.neighbour(0, Step::Down), 0);
    }
}
