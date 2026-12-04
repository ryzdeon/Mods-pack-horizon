//! Formatting helpers for debug screens: facing direction, pretty ids, in-game clock.
//!
//! No dependencies, so a native mod can carry it without registry crates.

/// The 4 horizontal directions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// +Z.
    South,
    /// −X.
    West,
    /// −Z.
    North,
    /// +X.
    East,
}

impl Direction {
    /// Direction a yaw faces (0° = south, 90° = west, 180° = north, 270° = east).
    pub fn from_yaw(yaw: f32) -> Self {
        let i = ((yaw / 90.0 + 0.5).floor() as i32).rem_euclid(4);
        match i {
            0 => Direction::South,
            1 => Direction::West,
            2 => Direction::North,
            _ => Direction::East,
        }
    }

    /// Lower-case name, as vanilla shows it.
    pub fn name(self) -> &'static str {
        match self {
            Direction::South => "south",
            Direction::West => "west",
            Direction::North => "north",
            Direction::East => "east",
        }
    }

    /// Axis hint, as vanilla shows it.
    pub fn axis_hint(self) -> &'static str {
        match self {
            Direction::South => "+Z",
            Direction::West => "-X",
            Direction::North => "-Z",
            Direction::East => "+X",
        }
    }
}

/// `minecraft:dark_forest` → `Dark Forest` (namespace shown only if it is not `minecraft`).
pub fn pretty_id(id: &str) -> String {
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
    let name = path.rsplit('/').next().unwrap_or(path);
    let words: Vec<String> = name
        .split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        })
        .collect();
    let pretty = words.join(" ");
    if ns == "minecraft" {
        pretty
    } else {
        format!("{pretty} ({ns})")
    }
}

/// `day_time` ticks → (day number, "HH:MM") with 0 ticks = 06:00.
pub fn day_and_clock(day_time: i64) -> (i64, String) {
    let day = day_time.div_euclid(24_000);
    let t = day_time.rem_euclid(24_000);
    let minutes_total = (t * 60 / 1000 + 6 * 60) % (24 * 60);
    (day, format!("{:02}:{:02}", minutes_total / 60, minutes_total % 60))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(Direction::from_yaw(0.0), Direction::South);
        assert_eq!(Direction::from_yaw(90.0), Direction::West);
        assert_eq!(Direction::from_yaw(-90.0), Direction::East);
        assert_eq!(Direction::from_yaw(-170.0), Direction::North);
        assert_eq!(pretty_id("minecraft:dark_forest"), "Dark Forest");
        assert_eq!(pretty_id("create:brass_casing"), "Brass Casing (create)");
        assert_eq!(day_and_clock(18_000), (0, "00:00".into()));
        assert_eq!(day_and_clock(-1_000), (-1, "05:00".into()));
    }
}
