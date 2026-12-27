//! Where everything in the window is, in device-independent pixels.
//!
//! The window's library ends the process when it gets a size that it refuses, so every size comes
//! from here, where it is finite and at least 1.

/// The height of the title bar.
pub const TITLE_BAR: f64 = 48.0;

/// The space above the first row of tiles.
const TOP: f64 = 4.0;
/// From the edge of a plate to the picture in it.
const INSET: f64 = 8.0;
/// Below the picture: 8 of space, a line of 20 for the name and 12 of padding.
const BELOW: f64 = 40.0;

/// A place in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Place {
    fn middle(&self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

/// The lengths for one size of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// The size of the window.
    pub window: (f64, f64),
    pub is_narrow: bool,
    /// Between the edge of the window and the plates.
    pub margin: f64,
    /// Between two plates. A cell has half of it on each side.
    pub gap: f64,
    pub columns: usize,
    /// A cell of the grid. The cells have no space between them.
    pub cell: (f64, f64),
    /// The picture of a tile.
    pub picture: (f64, f64),
    /// The cover of an open game, which fills the window and reaches over two of its edges.
    pub hero: Place,
    /// The width of the card of an open game.
    pub card: f64,
    /// The width of a line between two steps in the card.
    pub step_line: f64,
}

impl Layout {
    /// From the size of the window.
    pub fn new(width: f64, height: f64) -> Self {
        let (width, height) = (length(width), length(height));
        let is_narrow = width <= 560.0;
        let (margin, gap) = if is_narrow { (8.0, 0.0) } else { (24.0, 8.0) };
        let inner = length(width - 2.0 * margin);
        let columns = match is_narrow {
            true => 2,
            false => (((inner + 8.0) / 300.0) as usize).max(3),
        };
        let cell = (inner + gap) / columns as f64;
        let picture = wide((cell - gap - 2.0 * INSET).max(16.0));
        let hero = wide(width.max(height * 16.0 / 9.0));
        let card = length((width - 32.0).min(520.0));
        let steps_padding = if is_narrow { 18.0 } else { 28.0 };
        Self {
            window: (width, height),
            is_narrow,
            margin,
            gap,
            columns,
            cell: (length(cell), picture.1 + INSET + BELOW + gap),
            picture,
            hero: Place {
                x: (width - hero.0) / 2.0,
                y: (height - hero.1) / 2.0,
                width: hero.0,
                height: hero.1,
            },
            card,
            // The border of 1 on both sides and four circles of 40, then 8 at both ends of a line.
            // Whole, and 1 less: Windows rounds each part to pixels, and a row that gets wider than
            // its place is cut off on all sides, so the ring would lose its top.
            step_line: length(((card - 2.0 - 2.0 * steps_padding - 160.0) / 3.0 - 17.0).floor()),
        }
    }

    /// The left edge of the first cell. Half a gap lies between it and the first plate.
    pub fn grid_x(&self) -> f64 {
        self.margin - self.gap / 2.0
    }

    /// The top edge of the first cell below the title bar, before any scrolling.
    pub fn grid_y(&self) -> f64 {
        TOP - self.gap / 2.0
    }

    /// The picture of this tile in the window.
    pub fn tile(&self, index: usize, scroll: f64) -> Place {
        let (column, row) = (index % self.columns, index / self.columns);
        let inset = self.gap / 2.0 + INSET;
        Place {
            x: self.grid_x() + column as f64 * self.cell.0 + inset,
            y: TITLE_BAR + self.grid_y() - scroll + row as f64 * self.cell.1 + inset,
            width: self.picture.0,
            height: self.picture.1,
        }
    }

    /// The scale around its middle and the movement that put the hero exactly over this tile.
    pub fn over(&self, tile: Place) -> (f64, f64, f64) {
        let ((x, y), (hero_x, hero_y)) = (tile.middle(), self.hero.middle());
        (tile.width / self.hero.width, x - hero_x, y - hero_y)
    }
}

/// A size that the window's library takes. `max` turns NaN into 1.
fn length(value: f64) -> f64 {
    let value = value.max(1.0);
    if value.is_finite() { value } else { 1.0 }
}

/// 16:9 with this width.
fn wide(width: f64) -> (f64, f64) {
    (width, width * 9.0 / 16.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [(f64, f64); 8] = [
        (480.0, 420.0),
        (560.0, 900.0),
        (561.0, 420.0),
        (600.0, 600.0),
        (960.0, 600.0),
        (1239.0, 700.0),
        (1920.0, 1080.0),
        (3440.0, 1392.5),
    ];

    fn is_near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn columns() {
        for (width, columns) in [
            (480.0, 2),
            (560.0, 2),
            (561.0, 3),
            (600.0, 3),
            (960.0, 3),
            (1239.0, 3),
            (1240.0, 4),
            (1280.0, 4),
        ] {
            assert_eq!(Layout::new(width, 600.0).columns, columns, "{width}");
        }
    }

    #[test]
    fn tiles() {
        let layout = Layout::new(960.0, 600.0);
        let first = layout.tile(0, 0.0);
        assert_eq!((first.x, first.y), (32.0, 60.0));
        let second = layout.tile(1, 0.0);
        assert!(is_near(second.x - first.x - first.width, 24.0));
        let third = layout.tile(2, 0.0);
        assert!(is_near(third.x + third.width, 960.0 - 32.0));
        let below = layout.tile(3, 0.0);
        assert_eq!(below.x, first.x);
        // The name with its spaces, the gap, and the inset of the next plate.
        assert!(is_near(below.y - first.y - first.height, 40.0 + 8.0 + 8.0));
        assert_eq!(layout.tile(3, 100.0).y, below.y - 100.0);

        let narrow = Layout::new(480.0, 600.0);
        let first = narrow.tile(0, 0.0);
        assert_eq!((first.x, first.y), (16.0, 60.0));
        assert!(is_near(narrow.tile(1, 0.0).x + first.width, 480.0 - 16.0));
    }

    #[test]
    fn the_hero_covers_the_window_and_its_tile() {
        for (width, height) in SIZES {
            let layout = Layout::new(width, height);
            let hero = layout.hero;
            assert!(is_near(hero.width / hero.height, 16.0 / 9.0));
            assert!(hero.x <= 1e-6 && hero.y <= 1e-6);
            assert!(hero.x + hero.width >= width - 1e-6);
            assert!(hero.y + hero.height >= height - 1e-6);
            assert!(is_near(hero.width, width) || is_near(hero.height, height));

            for index in 0..7 {
                let tile = layout.tile(index, 33.5);
                let (scale, dx, dy) = layout.over(tile);
                let (x, y) = hero.middle();
                let (half_width, half_height) =
                    (hero.width * scale / 2.0, hero.height * scale / 2.0);
                assert!(is_near(x + dx - half_width, tile.x));
                assert!(is_near(y + dy - half_height, tile.y));
                assert!(is_near(2.0 * half_width, tile.width));
                assert!(is_near(2.0 * half_height, tile.height));
            }
        }
    }

    #[test]
    fn card() {
        let layout = Layout::new(960.0, 600.0);
        assert_eq!(layout.card, 520.0);
        // The row is a little smaller than its place.
        let free = 520.0 - (3.0 * (layout.step_line + 16.0) + 160.0 + 56.0 + 2.0);
        assert!((3.0..6.0).contains(&free), "{free}");
        let narrow = Layout::new(480.0, 600.0);
        assert_eq!(narrow.card, 448.0);
        let free = 448.0 - (3.0 * (narrow.step_line + 16.0) + 160.0 + 36.0 + 2.0);
        assert!((3.0..6.0).contains(&free), "{free}");
    }

    #[test]
    fn every_length_is_accepted() {
        let odd = [0.0, -5.0, 1.0, 17.0, 60.0, 1e6];
        let odd = odd.into_iter().chain([f64::NAN, f64::INFINITY]);
        let odd = odd.flat_map(|a| [(a, a), (a, 600.0), (960.0, a)]);
        for (width, height) in odd.chain(SIZES) {
            let layout = Layout::new(width, height);
            for length in [
                layout.cell.0,
                layout.cell.1,
                layout.picture.0,
                layout.picture.1,
                layout.hero.width,
                layout.hero.height,
                layout.card,
                layout.step_line,
            ] {
                assert!(
                    length.is_finite() && length >= 1.0,
                    "{width}x{height}: {layout:?}"
                );
            }
        }
    }
}
