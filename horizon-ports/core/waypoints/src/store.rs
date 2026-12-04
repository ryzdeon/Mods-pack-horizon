//! Waypoints of one world or server.

use serde::{Deserialize, Serialize};

/// A block position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct BlockPos {
    /// X.
    pub x: i32,
    /// Y.
    pub y: i32,
    /// Z.
    pub z: i32,
}

impl BlockPos {
    /// Euclidean distance between block positions.
    pub fn distance(self, other: BlockPos) -> f64 {
        let dx = f64::from(self.x - other.x);
        let dy = f64::from(self.y - other.y);
        let dz = f64::from(self.z - other.z);
        (dx * dx + dy * dy + dz * dz).sqrt()
    }

    /// Chunk coordinates.
    pub fn chunk(self) -> (i32, i32) {
        (self.x >> 4, self.z >> 4)
    }
}

/// Kind of waypoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaypointKind {
    /// Made by the player.
    #[default]
    Normal,
    /// Placed automatically where the player died.
    Death,
    /// Removed when the player reaches it.
    Temporary,
}

/// One waypoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Waypoint {
    /// Unique id within its store.
    pub id: u64,
    /// Name.
    pub name: String,
    /// One or two characters drawn on the map.
    pub initials: String,
    /// Position.
    pub pos: BlockPos,
    /// Dimension id, e.g. `minecraft:overworld`.
    pub dimension: String,
    /// Colour, `0xRRGGBB`.
    pub color: u32,
    /// Shown on the maps.
    #[serde(default = "yes")]
    pub visible: bool,
    /// Kind.
    #[serde(default)]
    pub kind: WaypointKind,
    /// Creation time, Unix seconds.
    #[serde(default)]
    pub created: u64,
}

fn yes() -> bool {
    true
}

/// Up to two upper-case initials from a name: first letter of the first two words,
/// or the first two characters of a single word.
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let mut out = String::new();
    match words.as_slice() {
        [] => {}
        [one] => out.extend(one.chars().take(2)),
        [a, b, ..] => {
            out.extend(a.chars().next());
            out.extend(b.chars().next());
        }
    }
    out.to_uppercase()
}

/// Which world or server waypoints belong to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum WorldKey {
    /// A single-player world, by folder name.
    Singleplayer(String),
    /// A server, by the address typed in the server list (`host` or `host:port`).
    Server(String),
}

impl WorldKey {
    /// A folder name safe on every OS, unique per world or server.
    pub fn folder_name(&self) -> String {
        let (prefix, raw) = match self {
            WorldKey::Singleplayer(n) => ("sp_", n.as_str()),
            WorldKey::Server(a) => ("mp_", a.as_str()),
        };
        let mut out = String::from(prefix);
        for c in raw.trim().to_lowercase().chars().take(80) {
            out.push(if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' });
        }
        out
    }
}

/// Sort order for lists.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SortBy {
    /// Alphabetical, ignoring case.
    Name,
    /// Nearest first, from this position.
    Distance(BlockPos),
    /// Newest first.
    Newest,
}

/// Waypoints of one world or server, all dimensions.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WaypointStore {
    /// File format version.
    #[serde(default = "format_version")]
    pub format: u32,
    next_id: u64,
    #[serde(default, rename = "waypoint")]
    waypoints: Vec<Waypoint>,
}

fn format_version() -> u32 {
    1
}

/// Error while reading a store file.
#[derive(Debug)]
pub struct LoadError(String);

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cannot read waypoints: {}", self.0)
    }
}

impl std::error::Error for LoadError {}

impl WaypointStore {
    /// An empty store.
    pub fn new() -> Self {
        WaypointStore { format: format_version(), next_id: 1, waypoints: Vec::new() }
    }

    /// All waypoints, in insertion order.
    pub fn all(&self) -> &[Waypoint] {
        &self.waypoints
    }

    /// Adds a waypoint and returns its id (the `id` field of `w` is replaced).
    pub fn add(&mut self, mut w: Waypoint) -> u64 {
        self.next_id = self.next_id.max(1);
        w.id = self.next_id;
        self.next_id += 1;
        if w.initials.is_empty() {
            w.initials = initials(&w.name);
        }
        self.waypoints.push(w);
        self.next_id - 1
    }

    /// Removes a waypoint. Returns it if it existed.
    pub fn remove(&mut self, id: u64) -> Option<Waypoint> {
        let i = self.waypoints.iter().position(|w| w.id == id)?;
        Some(self.waypoints.remove(i))
    }

    /// A waypoint by id.
    pub fn get(&self, id: u64) -> Option<&Waypoint> {
        self.waypoints.iter().find(|w| w.id == id)
    }

    /// A waypoint by id, to edit it.
    pub fn get_mut(&mut self, id: u64) -> Option<&mut Waypoint> {
        self.waypoints.iter_mut().find(|w| w.id == id)
    }

    /// Visible waypoints of a dimension.
    pub fn visible_in<'a>(&'a self, dimension: &'a str) -> impl Iterator<Item = &'a Waypoint> + 'a {
        self.waypoints.iter().filter(move |w| w.visible && w.dimension == dimension)
    }

    /// Records a death: adds a death waypoint and keeps only the `keep` most recent ones
    /// (0 = keep none). Returns the new waypoint's id, if one was kept.
    pub fn record_death(&mut self, name: &str, pos: BlockPos, dimension: &str, now: u64, keep: usize) -> Option<u64> {
        let id = self.add(Waypoint {
            id: 0,
            name: name.to_owned(),
            initials: String::from("X"),
            pos,
            dimension: dimension.to_owned(),
            color: 0xFF5555,
            visible: true,
            kind: WaypointKind::Death,
            created: now,
        });
        let mut deaths: Vec<(u64, u64)> =
            self.waypoints.iter().filter(|w| w.kind == WaypointKind::Death).map(|w| (w.created, w.id)).collect();
        deaths.sort_by(|a, b| b.cmp(a));
        let drop: Vec<u64> = deaths.into_iter().skip(keep).map(|(_, id)| id).collect();
        self.waypoints.retain(|w| !drop.contains(&w.id));
        self.get(id).map(|w| w.id)
    }

    /// Removes temporary waypoints of `dimension` within `radius` blocks of `pos`
    /// (call when the player moves). Returns how many were removed.
    pub fn reach_temporary(&mut self, pos: BlockPos, dimension: &str, radius: f64) -> usize {
        let before = self.waypoints.len();
        self.waypoints.retain(|w| {
            !(w.kind == WaypointKind::Temporary && w.dimension == dimension && w.pos.distance(pos) <= radius)
        });
        before - self.waypoints.len()
    }

    /// Waypoints whose name contains `query` (ignoring case), sorted.
    pub fn search(&self, query: &str, sort: SortBy) -> Vec<&Waypoint> {
        let q = query.trim().to_lowercase();
        let mut out: Vec<&Waypoint> =
            self.waypoints.iter().filter(|w| q.is_empty() || w.name.to_lowercase().contains(&q)).collect();
        match sort {
            SortBy::Name => out.sort_by_cached_key(|w| w.name.to_lowercase()),
            SortBy::Distance(from) => out.sort_by(|a, b| a.pos.distance(from).total_cmp(&b.pos.distance(from))),
            SortBy::Newest => out.sort_by(|a, b| b.created.cmp(&a.created).then(b.id.cmp(&a.id))),
        }
        out
    }

    /// Serializes to TOML.
    pub fn to_toml(&self) -> String {
        // Serializing plain data to TOML cannot fail.
        toml::to_string_pretty(self).unwrap_or_default()
    }

    /// Reads TOML written by [`WaypointStore::to_toml`].
    pub fn from_toml(text: &str) -> Result<Self, LoadError> {
        let mut s: WaypointStore = toml::from_str(text).map_err(|e| LoadError(e.to_string()))?;
        let max_id = s.waypoints.iter().map(|w| w.id).max().unwrap_or(0);
        s.next_id = s.next_id.max(max_id + 1);
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn wp(name: &str, x: i32, created: u64) -> Waypoint {
        Waypoint {
            id: 0,
            name: name.into(),
            initials: String::new(),
            pos: BlockPos { x, y: 64, z: 0 },
            dimension: "minecraft:overworld".into(),
            color: 0x55FF55,
            visible: true,
            kind: WaypointKind::Normal,
            created,
        }
    }

    #[test]
    fn initials_rules() {
        assert_eq!(initials("base"), "BA");
        assert_eq!(initials("Mine de fer"), "MD");
        assert_eq!(initials(""), "");
        assert_eq!(initials("é"), "É");
    }

    #[test]
    fn add_remove_search_sort() {
        let mut s = WaypointStore::new();
        let a = s.add(wp("Base", 100, 1));
        s.add(wp("Mine", 10, 3));
        s.add(wp("base nord", 1000, 2));
        assert_eq!(s.get(a).unwrap().initials, "BA");
        let names = |v: Vec<&Waypoint>| v.into_iter().map(|w| w.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(s.search("BASE", SortBy::Name)), vec!["Base", "base nord"]);
        assert_eq!(names(s.search("", SortBy::Distance(BlockPos::default()))), vec!["Mine", "Base", "base nord"]);
        assert_eq!(names(s.search("", SortBy::Newest)), vec!["Mine", "base nord", "Base"]);
        assert!(s.remove(a).is_some());
        assert!(s.remove(a).is_none());
    }

    #[test]
    fn deaths_keep_most_recent() {
        let mut s = WaypointStore::new();
        s.add(wp("Base", 0, 0));
        for t in 1..=5 {
            s.record_death("Mort", BlockPos { x: t, y: 0, z: 0 }, "minecraft:overworld", t as u64, 2);
        }
        let deaths: Vec<i32> =
            s.all().iter().filter(|w| w.kind == WaypointKind::Death).map(|w| w.pos.x).collect();
        assert_eq!(deaths, vec![4, 5]);
        assert_eq!(s.record_death("Mort", BlockPos::default(), "x", 9, 0), None);
        assert_eq!(s.all().len(), 1, "keep = 0 removes every death waypoint");
    }

    #[test]
    fn temporary_waypoints_disappear_when_reached() {
        let mut s = WaypointStore::new();
        let mut t = wp("Ici", 10, 0);
        t.kind = WaypointKind::Temporary;
        s.add(t);
        assert_eq!(s.reach_temporary(BlockPos { x: 100, y: 64, z: 0 }, "minecraft:overworld", 3.0), 0);
        assert_eq!(s.reach_temporary(BlockPos { x: 11, y: 64, z: 0 }, "minecraft:overworld", 3.0), 1);
    }

    #[test]
    fn toml_round_trip_keeps_ids_unique() {
        let mut s = WaypointStore::new();
        s.add(wp("Base", 1, 1));
        s.add(wp("Mine \"profonde\"", 2, 2));
        let text = s.to_toml();
        let mut back = WaypointStore::from_toml(&text).unwrap();
        assert_eq!(back, s);
        let id = back.add(wp("Nouveau", 3, 3));
        assert_eq!(id, 3);
        assert!(WaypointStore::from_toml("not = [valid").is_err());
    }

    #[test]
    fn folder_names_are_safe_and_distinct() {
        assert_eq!(WorldKey::Server("Play.Example.com:25565".into()).folder_name(), "mp_play.example.com_25565");
        assert_eq!(WorldKey::Singleplayer("Mon monde/../x".into()).folder_name(), "sp_mon_monde_.._x");
        assert_ne!(WorldKey::Singleplayer("a".into()).folder_name(), WorldKey::Server("a".into()).folder_name());
    }
}
