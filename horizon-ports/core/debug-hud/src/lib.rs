//! A readable, configurable debug HUD (BetterF3-like).
//!
//! The game side fills a [`Snapshot`] with what it knows; [`render`] turns it into coloured
//! lines grouped in modules, following a [`HudConfig`] the player can edit: module order and
//! side, colours, lines on or off, spacers, text shadow, background, opening animation.
//!
//! Labels are translation keys (see [`label_en`] and [`label_fr`] for defaults) so the mod
//! can use the game's language files. BetterF3 is MIT; this is an independent implementation.

use serde::{Deserialize, Serialize};

/// Which side of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Left column.
    #[default]
    Left,
    /// Right column.
    Right,
}

/// A line of a module, with its on/off switch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineConfig {
    /// Line id (see [`Line`]).
    pub line: Line,
    /// Shown.
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

/// Every line the HUD can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Line {
    /// Game version and brand.
    Version,
    /// Frames per second.
    Fps,
    /// Exact position.
    Xyz,
    /// Block position.
    Block,
    /// Chunk and position inside it.
    Chunk,
    /// Facing direction, yaw and pitch.
    Facing,
    /// Dimension.
    Dimension,
    /// Biome.
    Biome,
    /// Sky and block light.
    Light,
    /// Day count and time of day.
    Time,
    /// Memory use.
    Memory,
    /// Targeted block.
    TargetBlock,
    /// Targeted entity.
    TargetEntity,
}

/// One module: a titled group of lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleConfig {
    /// Module id (free text, also its translation key suffix).
    pub id: String,
    /// Shown.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Side.
    #[serde(default)]
    pub side: Side,
    /// Colour of the labels, `0xRRGGBB`.
    pub label_color: u32,
    /// Colour of the values, `0xRRGGBB`.
    pub value_color: u32,
    /// Lines, in order.
    pub lines: Vec<LineConfig>,
}

/// An entry of a column: a module or an empty line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Entry {
    /// A module.
    Module(ModuleConfig),
    /// An empty line.
    Spacer {
        /// Side.
        #[serde(default)]
        side: Side,
    },
}

impl Entry {
    fn side(&self) -> Side {
        match self {
            Entry::Module(m) => m.side,
            Entry::Spacer { side } => *side,
        }
    }
}

/// The whole HUD configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HudConfig {
    /// Text shadow.
    pub shadow: bool,
    /// Background behind the lines, `0xAARRGGBB` (alpha 0 = none).
    pub background: u32,
    /// Slide in and out.
    pub animation: bool,
    /// Animation speed: full slide takes `1 / speed` seconds.
    pub animation_speed: f32,
    /// FPS at or above this is green.
    pub fps_good: u32,
    /// FPS at or above this (and below `fps_good`) is yellow; lower is red.
    pub fps_ok: u32,
    /// Entries in order (each goes to its side). Last, so TOML writes plain values first.
    #[serde(rename = "entry")]
    pub entries: Vec<Entry>,
}

fn module(id: &str, side: Side, label: u32, value: u32, lines: &[Line]) -> Entry {
    Entry::Module(ModuleConfig {
        id: id.into(),
        enabled: true,
        side,
        label_color: label,
        value_color: value,
        lines: lines.iter().map(|l| LineConfig { line: *l, enabled: true }).collect(),
    })
}

impl Default for HudConfig {
    fn default() -> Self {
        use Line::*;
        HudConfig {
            entries: vec![
                module("minecraft", Side::Left, 0xFFAA00, 0xFFFFFF, &[Version, Fps]),
                Entry::Spacer { side: Side::Left },
                module("coordinates", Side::Left, 0x55FFFF, 0xFFFFFF, &[Xyz, Block, Chunk, Facing]),
                Entry::Spacer { side: Side::Left },
                module("location", Side::Left, 0x55FF55, 0xFFFFFF, &[Dimension, Biome, Light, Time]),
                module("system", Side::Right, 0xFF55FF, 0xFFFFFF, &[Memory]),
                Entry::Spacer { side: Side::Right },
                module("target", Side::Right, 0xFFFF55, 0xFFFFFF, &[TargetBlock, TargetEntity]),
            ],
            shadow: true,
            background: 0x9050_5050,
            animation: true,
            animation_speed: 6.0,
            fps_good: 60,
            fps_ok: 30,
        }
    }
}

impl HudConfig {
    /// Serializes to TOML.
    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }

    /// Reads TOML. Errors keep the message for the log.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }
}

/// What the game knows this frame. Missing values are skipped.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    /// e.g. `"26.3"`.
    pub version: Option<String>,
    /// e.g. `"horizon"`.
    pub brand: Option<String>,
    /// Frames per second.
    pub fps: Option<u32>,
    /// Exact position.
    pub position: Option<[f64; 3]>,
    /// Yaw and pitch, in degrees.
    pub rotation: Option<(f32, f32)>,
    /// Dimension id.
    pub dimension: Option<String>,
    /// Biome id.
    pub biome: Option<String>,
    /// Sky light and block light.
    pub light: Option<(u8, u8)>,
    /// Day time in ticks (`dayTime`, not wrapped).
    pub day_time: Option<i64>,
    /// Used and maximum memory, in bytes.
    pub memory: Option<(u64, u64)>,
    /// Targeted block id and position.
    pub target_block: Option<(String, [i32; 3])>,
    /// Targeted entity type id.
    pub target_entity: Option<String>,
}

/// One drawn line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rendered {
    /// A label and a value.
    Text {
        /// Side.
        side: Side,
        /// Translation key of the label.
        label: &'static str,
        /// Value text.
        value: String,
        /// Label colour.
        label_color: u32,
        /// Value colour.
        value_color: u32,
    },
    /// An empty line.
    Blank {
        /// Side.
        side: Side,
    },
}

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

fn mib(bytes: u64) -> u64 {
    bytes / (1024 * 1024)
}

fn fps_color(cfg: &HudConfig, fps: u32) -> u32 {
    if fps >= cfg.fps_good {
        0x55FF55
    } else if fps >= cfg.fps_ok {
        0xFFFF55
    } else {
        0xFF5555
    }
}

fn line_text(line: Line, s: &Snapshot, cfg: &HudConfig) -> Option<(&'static str, String, Option<u32>)> {
    Some(match line {
        Line::Version => {
            let v = s.version.as_deref()?;
            let text = match s.brand.as_deref() {
                Some(b) => format!("{v} ({b})"),
                None => v.to_owned(),
            };
            ("debughud.line.version", text, None)
        }
        Line::Fps => {
            let fps = s.fps?;
            ("debughud.line.fps", fps.to_string(), Some(fps_color(cfg, fps)))
        }
        Line::Xyz => {
            let [x, y, z] = s.position?;
            ("debughud.line.xyz", format!("{x:.3} / {y:.3} / {z:.3}"), None)
        }
        Line::Block => {
            let [x, y, z] = s.position?.map(|v| v.floor() as i64);
            ("debughud.line.block", format!("{x} {y} {z}"), None)
        }
        Line::Chunk => {
            let [x, y, z] = s.position?.map(|v| v.floor() as i64);
            let text = format!(
                "{} {} {} in {} {} {}",
                x.rem_euclid(16),
                y.rem_euclid(16),
                z.rem_euclid(16),
                x.div_euclid(16),
                y.div_euclid(16),
                z.div_euclid(16)
            );
            ("debughud.line.chunk", text, None)
        }
        Line::Facing => {
            let (yaw, pitch) = s.rotation?;
            let d = Direction::from_yaw(yaw);
            let wrapped = (yaw + 180.0).rem_euclid(360.0) - 180.0;
            ("debughud.line.facing", format!("{} ({}) ({wrapped:.1} / {pitch:.1})", d.name(), d.axis_hint()), None)
        }
        Line::Dimension => ("debughud.line.dimension", pretty_id(s.dimension.as_deref()?), None),
        Line::Biome => ("debughud.line.biome", pretty_id(s.biome.as_deref()?), None),
        Line::Light => {
            let (sky, block) = s.light?;
            ("debughud.line.light", format!("{sky} sky, {block} block"), None)
        }
        Line::Time => {
            let (day, clock) = day_and_clock(s.day_time?);
            ("debughud.line.time", format!("{clock} (day {day})"), None)
        }
        Line::Memory => {
            let (used, max) = s.memory?;
            let pct = used.saturating_mul(100).checked_div(max).unwrap_or(0);
            ("debughud.line.memory", format!("{pct}% {}/{} MiB", mib(used), mib(max)), None)
        }
        Line::TargetBlock => {
            let (id, [x, y, z]) = s.target_block.as_ref()?;
            ("debughud.line.target_block", format!("{} ({x} {y} {z})", pretty_id(id)), None)
        }
        Line::TargetEntity => ("debughud.line.target_entity", pretty_id(s.target_entity.as_deref()?), None),
    })
}

/// Lines to draw, left column first then right column, each in configuration order.
/// Disabled modules and lines, and lines without data, are skipped; a module with no line
/// left produces nothing. Reuse `out` between frames.
pub fn render_into(cfg: &HudConfig, s: &Snapshot, out: &mut Vec<Rendered>) {
    out.clear();
    for side in [Side::Left, Side::Right] {
        for entry in cfg.entries.iter().filter(|e| e.side() == side) {
            match entry {
                Entry::Spacer { side } => out.push(Rendered::Blank { side: *side }),
                Entry::Module(m) if m.enabled => {
                    for l in m.lines.iter().filter(|l| l.enabled) {
                        if let Some((label, value, color)) = line_text(l.line, s, cfg) {
                            out.push(Rendered::Text {
                                side,
                                label,
                                value,
                                label_color: m.label_color,
                                value_color: color.unwrap_or(m.value_color),
                            });
                        }
                    }
                }
                Entry::Module(_) => {}
            }
        }
    }
}

/// Convenience wrapper around [`render_into`].
pub fn render(cfg: &HudConfig, s: &Snapshot) -> Vec<Rendered> {
    let mut out = Vec::new();
    render_into(cfg, s, &mut out);
    out
}

/// Opening / closing animation.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Slide {
    progress: f32,
}

impl Slide {
    /// Advances by `dt` seconds toward open (1) or closed (0). Returns the eased progress.
    pub fn update(&mut self, open: bool, dt: f32, cfg: &HudConfig) -> f32 {
        if !cfg.animation || cfg.animation_speed <= 0.0 {
            self.progress = if open { 1.0 } else { 0.0 };
        } else {
            let step = dt.max(0.0) * cfg.animation_speed;
            self.progress = if open { (self.progress + step).min(1.0) } else { (self.progress - step).max(0.0) };
        }
        self.eased()
    }

    /// Eased progress (cubic ease-out).
    pub fn eased(&self) -> f32 {
        1.0 - (1.0 - self.progress).powi(3)
    }

    /// True when fully closed (nothing to draw).
    pub fn is_closed(&self) -> bool {
        self.progress <= 0.0
    }

    /// Horizontal offset of a column of width `w`: slides in from its screen edge.
    pub fn offset(&self, side: Side, width: f32) -> f32 {
        let hidden = (1.0 - self.eased()) * width;
        match side {
            Side::Left => -hidden,
            Side::Right => hidden,
        }
    }
}

/// Default English label for a translation key.
pub fn label_en(key: &str) -> &'static str {
    match key {
        "debughud.line.version" => "Minecraft",
        "debughud.line.fps" => "FPS",
        "debughud.line.xyz" => "XYZ",
        "debughud.line.block" => "Block",
        "debughud.line.chunk" => "Chunk",
        "debughud.line.facing" => "Facing",
        "debughud.line.dimension" => "Dimension",
        "debughud.line.biome" => "Biome",
        "debughud.line.light" => "Light",
        "debughud.line.time" => "Time",
        "debughud.line.memory" => "Memory",
        "debughud.line.target_block" => "Looking at block",
        "debughud.line.target_entity" => "Looking at entity",
        _ => "?",
    }
}

/// Default French label for a translation key.
pub fn label_fr(key: &str) -> &'static str {
    match key {
        "debughud.line.version" => "Minecraft",
        "debughud.line.fps" => "IPS",
        "debughud.line.xyz" => "XYZ",
        "debughud.line.block" => "Bloc",
        "debughud.line.chunk" => "Chunk",
        "debughud.line.facing" => "Direction",
        "debughud.line.dimension" => "Dimension",
        "debughud.line.biome" => "Biome",
        "debughud.line.light" => "Lumière",
        "debughud.line.time" => "Heure",
        "debughud.line.memory" => "Mémoire",
        "debughud.line.target_block" => "Bloc visé",
        "debughud.line.target_entity" => "Entité visée",
        _ => "?",
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn snapshot() -> Snapshot {
        Snapshot {
            version: Some("26.3".into()),
            brand: Some("horizon".into()),
            fps: Some(45),
            position: Some([-0.5, 64.0, 17.25]),
            rotation: Some((185.0, -12.0)),
            dimension: Some("minecraft:overworld".into()),
            biome: Some("minecraft:dark_forest".into()),
            light: Some((15, 3)),
            day_time: Some(24_000 * 3 + 6_000),
            memory: Some((512 * 1024 * 1024, 2048 * 1024 * 1024)),
            target_block: Some(("minecraft:oak_log".into(), [1, 2, 3])),
            target_entity: None,
        }
    }

    fn value(lines: &[Rendered], key: &str) -> Option<String> {
        lines.iter().find_map(|l| match l {
            Rendered::Text { label, value, .. } if *label == key => Some(value.clone()),
            _ => None,
        })
    }

    #[test]
    fn default_render() {
        let lines = render(&HudConfig::default(), &snapshot());
        assert_eq!(value(&lines, "debughud.line.version").unwrap(), "26.3 (horizon)");
        assert_eq!(value(&lines, "debughud.line.block").unwrap(), "-1 64 17");
        assert_eq!(value(&lines, "debughud.line.chunk").unwrap(), "15 0 1 in -1 4 1");
        assert_eq!(value(&lines, "debughud.line.facing").unwrap(), "north (-Z) (-175.0 / -12.0)");
        assert_eq!(value(&lines, "debughud.line.biome").unwrap(), "Dark Forest");
        assert_eq!(value(&lines, "debughud.line.time").unwrap(), "12:00 (day 3)");
        assert_eq!(value(&lines, "debughud.line.memory").unwrap(), "25% 512/2048 MiB");
        assert_eq!(value(&lines, "debughud.line.target_entity"), None, "missing data skipped");
        // Left column comes first, right column after.
        let first_right = lines
            .iter()
            .position(|l| matches!(l, Rendered::Text { side: Side::Right, .. } | Rendered::Blank { side: Side::Right }))
            .unwrap();
        assert!(lines[..first_right]
            .iter()
            .all(|l| matches!(l, Rendered::Text { side: Side::Left, .. } | Rendered::Blank { side: Side::Left })));
    }

    #[test]
    fn fps_colour_and_disabling() {
        let mut cfg = HudConfig::default();
        let lines = render(&cfg, &snapshot());
        let fps_color = lines.iter().find_map(|l| match l {
            Rendered::Text { label: "debughud.line.fps", value_color, .. } => Some(*value_color),
            _ => None,
        });
        assert_eq!(fps_color, Some(0xFFFF55));

        if let Entry::Module(m) = &mut cfg.entries[2] {
            m.lines[0].enabled = false;
        }
        if let Entry::Module(m) = &mut cfg.entries[4] {
            m.enabled = false;
        }
        let lines = render(&cfg, &snapshot());
        assert_eq!(value(&lines, "debughud.line.xyz"), None);
        assert_eq!(value(&lines, "debughud.line.biome"), None);
        assert!(value(&lines, "debughud.line.block").is_some());
    }

    #[test]
    fn helpers() {
        assert_eq!(Direction::from_yaw(0.0), Direction::South);
        assert_eq!(Direction::from_yaw(90.0), Direction::West);
        assert_eq!(Direction::from_yaw(-90.0), Direction::East);
        assert_eq!(Direction::from_yaw(-170.0), Direction::North);
        assert_eq!(pretty_id("create:brass_casing"), "Brass Casing (create)");
        assert_eq!(day_and_clock(18_000), (0, "00:00".into()));
        assert_eq!(day_and_clock(-1_000), (-1, "05:00".into()));
        assert_eq!(label_fr("debughud.line.light"), "Lumière");
        assert_eq!(label_en("unknown"), "?");
    }

    #[test]
    fn slide_animation() {
        let cfg = HudConfig::default();
        let mut s = Slide::default();
        assert!(s.is_closed());
        let half = s.update(true, 1.0 / 12.0, &cfg);
        assert!(half > 0.5 && half < 1.0, "eased {half}");
        assert!(s.offset(Side::Left, 100.0) < 0.0 && s.offset(Side::Right, 100.0) > 0.0);
        assert!((s.update(true, 10.0, &cfg) - 1.0).abs() < 1e-6);
        s.update(false, 10.0, &cfg);
        assert!(s.is_closed());
        let instant = HudConfig { animation: false, ..cfg };
        assert!((Slide::default().update(true, 0.0, &instant) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn config_toml_round_trip() {
        let cfg = HudConfig::default();
        let back = HudConfig::from_toml(&cfg.to_toml()).unwrap();
        assert_eq!(back, cfg);
        assert!(HudConfig::from_toml("shadow = 3").is_err());
    }
}
