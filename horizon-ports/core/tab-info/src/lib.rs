//! Tab list helpers (Better Tab Info-like): TPS estimated on the client, numeric ping,
//! colours, and a scrollable grid with a chosen number of rows and columns.
//!
//! Works on any server: the TPS comes from the world time the server sends (about once per
//! second in vanilla), compared with the client's own clock. Better Tab Info is MIT; this is
//! an independent implementation.

use std::collections::VecDeque;

/// Text colours used for the values (`0xRRGGBB`, Minecraft text colours).
pub mod color {
    /// Green.
    pub const GREEN: u32 = 0x55FF55;
    /// Yellow.
    pub const YELLOW: u32 = 0xFFFF55;
    /// Gold.
    pub const GOLD: u32 = 0xFFAA00;
    /// Red.
    pub const RED: u32 = 0xFF5555;
    /// Gray (unknown).
    pub const GRAY: u32 = 0xAAAAAA;
}

/// Estimates the server's ticks per second from world time updates.
#[derive(Debug, Clone)]
pub struct TpsEstimator {
    samples: VecDeque<(u64, i64)>,
    window: usize,
    max_tps: f32,
    stale_after_ms: u64,
}

impl Default for TpsEstimator {
    fn default() -> Self {
        Self::new(10, 20.0, 5_000)
    }
}

impl TpsEstimator {
    /// `window`: how many updates to average over (at least 2); `max_tps`: highest value
    /// shown (20 unless the server changed its tick rate); `stale_after_ms`: no estimate if
    /// no update came for that long.
    pub fn new(window: usize, max_tps: f32, stale_after_ms: u64) -> Self {
        TpsEstimator { samples: VecDeque::with_capacity(window.max(2)), window: window.max(2), max_tps, stale_after_ms }
    }

    /// Records a world time update received at `now_ms` (client monotonic clock).
    /// A jump backwards (new world, `/time set`) restarts the estimate, and so does a gap
    /// longer than `stale_after_ms`: a paused single player world stops its clock, and the
    /// pause must not count as lag.
    pub fn on_time_update(&mut self, now_ms: u64, game_time: i64) {
        if let Some(&(t, g)) = self.samples.back() {
            if game_time < g || now_ms < t || now_ms - t > self.stale_after_ms {
                self.samples.clear();
            }
        }
        if self.samples.len() == self.window {
            self.samples.pop_front();
        }
        self.samples.push_back((now_ms, game_time));
    }

    /// Changes the highest TPS shown (when the server announces another tick rate).
    pub fn set_max_tps(&mut self, max_tps: f32) {
        self.max_tps = max_tps;
    }

    /// Current estimate, or `None` without enough recent data.
    pub fn tps(&self, now_ms: u64) -> Option<f32> {
        let &(t_last, g_last) = self.samples.back()?;
        let &(t_first, g_first) = self.samples.front()?;
        if now_ms.saturating_sub(t_last) > self.stale_after_ms || t_last <= t_first {
            return None;
        }
        let ticks = (g_last - g_first) as f64;
        let secs = (t_last - t_first) as f64 / 1000.0;
        Some(((ticks / secs) as f32).clamp(0.0, self.max_tps))
    }

    /// Forgets everything (disconnect).
    pub fn reset(&mut self) {
        self.samples.clear();
    }
}

/// Colour for a TPS value (relative to `max_tps`, normally 20).
pub fn tps_color(tps: Option<f32>, max_tps: f32) -> u32 {
    match tps {
        None => color::GRAY,
        Some(t) => {
            let r = if max_tps > 0.0 { t / max_tps } else { 0.0 };
            if r >= 0.975 {
                color::GREEN
            } else if r >= 0.75 {
                color::YELLOW
            } else if r >= 0.5 {
                color::GOLD
            } else {
                color::RED
            }
        }
    }
}

/// Colour for a ping in milliseconds (negative = unknown).
pub fn ping_color(ping_ms: i32) -> u32 {
    match ping_ms {
        i32::MIN..=-1 => color::GRAY,
        0..=100 => color::GREEN,
        101..=200 => color::YELLOW,
        201..=400 => color::GOLD,
        _ => color::RED,
    }
}

/// Number of signal bars vanilla shows for a ping (0 = unknown).
pub fn ping_bars(ping_ms: i32) -> u8 {
    match ping_ms {
        i32::MIN..=-1 => 0,
        0..=149 => 5,
        150..=299 => 4,
        300..=599 => 3,
        600..=999 => 2,
        _ => 1,
    }
}

/// Footer text pieces: `TPS: 19.8` and `Ping: 42 ms`, with their colours.
pub fn footer(tps: Option<f32>, max_tps: f32, own_ping_ms: Option<i32>) -> Vec<(String, u32)> {
    let mut out = vec![("TPS: ".to_owned(), color::GRAY)];
    out.push((tps.map_or("?".to_owned(), |t| format!("{t:.1}")), tps_color(tps, max_tps)));
    if let Some(p) = own_ping_ms {
        out.push(("  Ping: ".to_owned(), color::GRAY));
        out.push((if p < 0 { "?".to_owned() } else { format!("{p} ms") }, ping_color(p)));
    }
    out
}

/// What part of the list is visible and where each entry goes.
///
/// Entries fill the grid row by row (left to right, then down), so scrolling moves whole
/// rows. Vanilla fills column by column; row order is what makes vertical scrolling natural.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabView {
    /// Columns drawn.
    pub columns: usize,
    /// Rows drawn.
    pub rows: usize,
    /// Index of the first visible entry.
    pub first: usize,
    /// One past the last visible entry.
    pub end: usize,
    /// Total entries.
    pub total: usize,
}

impl TabView {
    /// Lays out `total` entries in at most `max_columns` × `max_rows`, scrolled down by
    /// `scroll_rows` rows (clamped).
    pub fn new(total: usize, max_columns: usize, max_rows: usize, scroll_rows: usize) -> Self {
        let max_columns = max_columns.max(1);
        let max_rows = max_rows.max(1);
        let columns = total.div_ceil(max_rows).clamp(1, max_columns);
        let total_rows = total.div_ceil(columns);
        let rows = total_rows.min(max_rows);
        let max_scroll = total_rows.saturating_sub(rows);
        let first = scroll_rows.min(max_scroll) * columns;
        let end = (first + rows * columns).min(total);
        TabView { columns, rows, first, end, total }
    }

    /// Row and column of a visible entry.
    pub fn cell(&self, index: usize) -> Option<(usize, usize)> {
        if index < self.first || index >= self.end {
            return None;
        }
        let i = index - self.first;
        Some((i / self.columns, i % self.columns))
    }

    /// True if there is more below or above (draw a scroll hint).
    pub fn can_scroll(&self) -> (bool, bool) {
        (self.first > 0, self.end < self.total)
    }

    /// Scroll position in rows.
    pub fn scroll_rows(&self) -> usize {
        self.first / self.columns.max(1)
    }
}

/// Sort key matching vanilla's order: spectators last, then team name, then player name
/// ignoring case.
pub fn sort_key(spectator: bool, team: Option<&str>, name: &str) -> (bool, String, String) {
    (spectator, team.unwrap_or("").to_owned(), name.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tps_from_time_updates() {
        let mut e = TpsEstimator::default();
        assert_eq!(e.tps(0), None);
        // Healthy server: 20 ticks per second.
        for i in 0..5u64 {
            e.on_time_update(i * 1000, (i * 20) as i64);
        }
        assert_eq!(e.tps(4000), Some(20.0));
        // Lagging server: next updates only advance 10 ticks per second.
        let mut lag = TpsEstimator::new(3, 20.0, 5000);
        for i in 0..3u64 {
            lag.on_time_update(i * 1000, (i * 10) as i64);
        }
        assert_eq!(lag.tps(2000), Some(10.0));
        assert_eq!(lag.tps(9000), None, "stale");
        // Time set backwards: restart.
        lag.on_time_update(3000, 0);
        assert_eq!(lag.tps(3000), None);
        // Never above the maximum.
        let mut fast = TpsEstimator::default();
        fast.on_time_update(0, 0);
        fast.on_time_update(1000, 25);
        assert_eq!(fast.tps(1000), Some(20.0));
        // A paused world (no updates for a minute) does not read as lag afterwards.
        let mut paused = TpsEstimator::default();
        for i in 0..5u64 {
            paused.on_time_update(i * 1000, (i * 20) as i64);
        }
        paused.on_time_update(64_000, 100);
        assert_eq!(paused.tps(64_000), None, "one update since the pause");
        paused.on_time_update(65_000, 120);
        assert_eq!(paused.tps(65_000), Some(20.0));
    }

    #[test]
    fn colours_and_bars() {
        assert_eq!(tps_color(Some(19.8), 20.0), color::GREEN);
        assert_eq!(tps_color(Some(16.0), 20.0), color::YELLOW);
        assert_eq!(tps_color(Some(11.0), 20.0), color::GOLD);
        assert_eq!(tps_color(Some(4.0), 20.0), color::RED);
        assert_eq!(tps_color(None, 20.0), color::GRAY);
        assert_eq!(ping_color(42), color::GREEN);
        assert_eq!(ping_color(-1), color::GRAY);
        assert_eq!(ping_bars(149), 5);
        assert_eq!(ping_bars(150), 4);
        assert_eq!(ping_bars(1000), 1);
        let f = footer(Some(19.96), 20.0, Some(42));
        assert_eq!(f[1].0, "20.0");
        assert_eq!(f[3].0, "42 ms");
    }

    #[test]
    fn grid_and_scrolling() {
        // 25 players, 2 columns × 10 rows: 13 rows in total, 3 can scroll.
        let v = TabView::new(25, 2, 10, 0);
        assert_eq!((v.columns, v.rows, v.first, v.end), (2, 10, 0, 20));
        assert_eq!(v.cell(3), Some((1, 1)));
        assert_eq!(v.cell(20), None);
        assert_eq!(v.can_scroll(), (false, true));
        let v = TabView::new(25, 2, 10, 99);
        assert_eq!((v.first, v.end, v.scroll_rows()), (6, 25, 3));
        assert_eq!(v.can_scroll(), (true, false));
        // Few players: one column, no scrolling.
        let v = TabView::new(4, 4, 20, 5);
        assert_eq!((v.columns, v.rows, v.first, v.end), (1, 4, 0, 4));
        // Empty list.
        let v = TabView::new(0, 4, 20, 0);
        assert_eq!((v.rows, v.first, v.end), (0, 0, 0));
    }

    #[test]
    fn vanilla_sort_order() {
        let mut players = [
            sort_key(true, None, "Zed"),
            sort_key(false, Some("b"), "amy"),
            sort_key(false, Some("a"), "Bob"),
            sort_key(false, Some("a"), "alice"),
        ];
        players.sort();
        let names: Vec<_> = players.iter().map(|p| p.2.as_str()).collect();
        assert_eq!(names, vec!["alice", "bob", "amy", "zed"]);
    }
}
