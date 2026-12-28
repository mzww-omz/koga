//! Tab stop management (HT, CHT, CBT, TBC, DECST8C-style default every 8).

/// Tab stops for a grid of `cols` columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabStops {
    stops: Vec<bool>,
}

impl TabStops {
    pub fn new(cols: usize) -> TabStops {
        let mut stops = vec![false; cols.max(1)];
        // Default: a stop every 8 columns.
        let mut i = 8;
        while i < stops.len() {
            stops[i] = true;
            i += 8;
        }
        TabStops { stops }
    }

    pub fn resize(&mut self, cols: usize) {
        let old = self.stops.len();
        if cols > old {
            self.stops.resize(cols, false);
            // Preserve the every-8 default for newly added columns when the
            // user has not customized stops there.
            let mut i = old + (8 - old % 8) % 8;
            while i < cols {
                if !self.stops[i] {
                    self.stops[i] = true;
                }
                i += 8;
            }
        } else {
            self.stops.truncate(cols.max(1));
        }
    }

    /// Move forward to the next tab stop from `col`. Returns the new column.
    pub fn next(&self, col: usize) -> usize {
        let mut c = col + 1;
        while c < self.stops.len() {
            if self.stops[c] {
                return c;
            }
            c += 1;
        }
        self.stops.len().saturating_sub(1)
    }

    /// Move backward to the previous tab stop from `col`.
    pub fn prev(&self, col: usize) -> usize {
        if col == 0 {
            return 0;
        }
        let mut c = col - 1;
        loop {
            if self.stops[c] {
                return c;
            }
            if c == 0 {
                return 0;
            }
            c -= 1;
        }
    }

    pub fn set(&mut self, col: usize) {
        if col < self.stops.len() {
            self.stops[col] = true;
        }
    }

    /// TBC: clear stop at `col`, or all stops when `all` is true.
    pub fn clear(&mut self, col: usize, all: bool) {
        if all {
            for s in self.stops.iter_mut() {
                *s = false;
            }
        } else if col < self.stops.len() {
            self.stops[col] = false;
        }
    }

    pub fn reset(&mut self) {
        let cols = self.stops.len();
        *self = TabStops::new(cols);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_stops_every_8() {
        let tabs = TabStops::new(80);
        assert_eq!(tabs.next(0), 8);
        assert_eq!(tabs.next(8), 16);
        assert_eq!(tabs.prev(8), 0);
        assert_eq!(tabs.prev(7), 0);
    }

    #[test]
    fn next_clamps_at_last_column() {
        let tabs = TabStops::new(10);
        assert_eq!(tabs.next(9), 9);
    }

    #[test]
    fn clear_all_and_set() {
        let mut tabs = TabStops::new(20);
        tabs.clear(0, true);
        assert_eq!(tabs.next(0), 19);
        tabs.set(3);
        assert_eq!(tabs.next(0), 3);
    }

    #[test]
    fn resize_keeps_existing_stops() {
        let mut tabs = TabStops::new(10);
        tabs.clear(0, true);
        tabs.set(2);
        tabs.resize(20);
        assert_eq!(tabs.next(0), 2);
    }
}
