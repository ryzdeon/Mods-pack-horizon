//! Minimap Plus: a minimap and a world map in the style of Xaero's (Xaero's Minimap and World
//! Map-like).
//!
//! * The mod reads the terrain itself: for each loaded chunk near the player, the surface
//!   height of every column (`client_surface_heights`), the block there and its map colour,
//!   and the water depth. The tiles are kept per world and per dimension in
//!   `horizon-mod-data/minimap_plus/`, so explored ground stays on the map.
//! * Minimap: drawn from those tiles with the map item's relief shading, a dark frame, the
//!   player's arrow, the cardinal letters, the waypoints and the coordinates under it. It
//!   takes the place Horizon keeps for a minimap in its corner (the `minimap` hook), so the
//!   other corner widgets stack below it.
//! * World map (`,`): a full screen of the explored world. Drag to move, scroll to zoom,
//!   right-click to remove the waypoint under the mouse or put one there, Escape to close.
//! * Menu (Y): the waypoints (show, hide, delete, death points) and every setting, changed
//!   with a click and saved to the settings file.
//! * Waypoints: initials in their colour, pinned to the rim when out of range; a key adds one
//!   where the player stands, another removes the nearest. A death point each time the player
//!   dies; temporary points vanish when reached. Kept in `config/minimap_plus/<world>.toml`.
//!
//! * Options, as Xaero's and XaeroPlus give them (all in the settings file): relief shading,
//!   opacity, frame, cardinal letters, chunk lines; lines under the minimap (coordinates, the
//!   matching Nether or Overworld coordinates, biome, time of day, light level, facing); a
//!   radar of players, monsters, animals and items, with names; waypoint names and beams of
//!   light in the world; coordinate and chunk lines on the world map, the height under the
//!   mouse, Space to centre on the player.
//!
//! The pictures are uploaded into the game's mod image slot (`mod_image`) only when they
//! change, at most once a tick. Settings in `config/minimap_plus-client.toml`; keys in
//! Controls. Client-side only: it shows what the client has loaded.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use hp_mapview::{render, split, region_of, Tile, TileStore, View, CHUNK, WATER};
use hp_waypoints::geometry::{clamp_to_shape, world_to_map, Shape, ZOOM_LEVELS};
use hp_waypoints::store::initials;
use hp_waypoints::{BlockPos, Waypoint, WaypointKind, WaypointStore, WorldKey, PALETTE};
use mod_api::{
    self, ClientHost, ClientTickPostEvent, Config, ConfigKind, ConfigLoadingEvent, ConfigPath, ConfigReloadingEvent,
    Corner, EffectCategory, Flow, Heightmap, HostBlockStates, HostSide, Hooks, KeyConflictContext, KeyRegistration,
    LivingRef, Minimap, MinimapEvent, RegisterConfigsEvent, Registrar, RegistrationContext, RenderGuiPostEvent,
    ScreenKeyPressedPreEvent, ScreenMouseButtonPressedPreEvent, ScreenMouseDraggedPreEvent,
    ScreenMouseScrolledPreEvent, ScreenRenderPostEvent, RenderLevelStage, RenderLevelStageEvent, WorldDepth,
    WorldLine,
};

const MOD_ID: &str = "minimap_plus";
/// Horizon's corner margin (`extras_hud::MARGIN`).
const MARGIN: f32 = 2.0;
/// The minimap picture's side, in pixels.
const MINIMAP_PX: usize = 128;
/// A square minimap's picture covers this much more than the map shows, so following the
/// player by shifting it never shows its edge.
const SQUARE_MARGIN: f32 = 1.25;
/// The game's shared mod image sprite.
const MOD_IMAGE: &str = "horizon/modimage";
const NOTICE_SECONDS: u64 = 3;
/// How close the nearest waypoint must be to be removed by the key, in blocks.
const REMOVE_RADIUS: f64 = 8.0;
/// Chunks read around the player, and how many per tick.
const SCAN_RADIUS: i32 = 6;
const SCAN_PER_TICK: usize = 1;
/// A chunk is read again after this many ticks (blocks change).
const RESCAN_TICKS: u64 = 1200;
/// A chunk the client does not hold yet is tried again after this many ticks.
const RETRY_TICKS: u64 = 40;
/// The tick counter's start: far enough from zero that a chunk marked as read in the past
/// (to be tried again soon) never wraps to "read at tick 0" in the first minute.
const TICK_START: u64 = 1 << 20;
/// Explored tiles are written at most this often, in seconds.
const SAVE_EVERY: u64 = 30;
/// World map zoom limits, blocks per pixel.
const WORLD_ZOOM: (f64, f64) = (0.25, 16.0);

const KEYS: [(&str, &str); 6] = [
    ("world_map", "key.keyboard.comma"),
    // Unbound by default: C is the camera zoom (Horizon's own). Set in Controls, or in the menu.
    ("zoom", "key.keyboard.unknown"),
    ("add_waypoint", "key.keyboard.k"),
    ("remove_waypoint", "key.keyboard.n"),
    ("toggle", "key.keyboard.unknown"),
    ("menu", "key.keyboard.y"),
];
/// The settings file, as `register_configs` names it.
const SETTINGS_FILE: &str = "minimap_plus-client.toml";

const DEFAULT_CONFIG: &str = "\
# Minimap Plus (minimap_plus). Saved changes apply in game within a second.
# Keys are in Options > Controls: , world map, Y menu (waypoints and these settings),
# K add a waypoint, N remove the nearest; the minimap zoom key is unbound by default.
# Waypoints are in config/minimap_plus/<world>.toml.

# Show the minimap: true or false.
enabled = true

# Corner: top_left, top_right, bottom_left or bottom_right. The top left keeps clear of
# server scoreboards (on the right); Horizon's FPS and ping move below the map.
corner = \"top_left\"

# Side length in GUI pixels (16 to 256).
size = 64

# Zoom level at start: 0 (closest) to 5. The zoom key goes through them.
zoom = 1

# Turn the map with the player (true) or keep north up (false).
rotate = false

# Round map (true) or square (false).
round = false

# How many death points to keep (0: none).
death_points = 3

# ---- Look ----
# Relief shading (slopes lighter or darker, water by depth): true or false (flat colours).
relief = true
# Map opacity, 0 to 255.
opacity = 255
# Dark frame around a square map: true or false.
frame = true
# N, S, E, W letters on the map: true or false.
cardinal_letters = true
# Chunk lines on the minimap (north-up only): true or false.
chunk_grid = false

# ---- Lines under the minimap ----
coordinates = true
# The matching Nether coordinates in the Overworld, and Overworld ones in the Nether.
cross_dimension_coordinates = true
biome = true
# In-game time of day (HH:MM).
game_time = false
# Block light level where you stand.
light_level = false
# The direction you face (N, NE, E...).
facing = false
# Dark box behind the lines: true or false.
info_background = true

# ---- Radar: who is around, as dots on the maps ----
radar_players = true
radar_hostile = true
radar_passive = false
radar_items = false
# Radar range in blocks (8 to 128).
radar_range = 48
# Player names next to their head on the minimap (always on the world map).
radar_names = true

# ---- Waypoints ----
# Waypoint names on the minimap (else their initials).
waypoint_names = false
# A beam of light at each waypoint in the world, seen through walls.
waypoint_beams = true
# Beams farther than this many blocks are not drawn.
beam_distance = 512

# ---- World map (Y) ----
# Coordinate lines with their values.
world_grid = true
# Chunk lines when zoomed in.
world_chunk_grid = true
";

#[derive(Clone, Copy)]
struct Settings {
    enabled: bool,
    corner: Corner,
    size: f32,
    zoom: usize,
    rotate: bool,
    round: bool,
    death_points: usize,
    relief: bool,
    opacity: u32,
    frame: bool,
    cardinal_letters: bool,
    chunk_grid: bool,
    coordinates: bool,
    cross_dimension_coordinates: bool,
    biome: bool,
    game_time: bool,
    light_level: bool,
    facing: bool,
    info_background: bool,
    radar_players: bool,
    radar_hostile: bool,
    radar_passive: bool,
    radar_items: bool,
    radar_range: f64,
    radar_names: bool,
    waypoint_names: bool,
    waypoint_beams: bool,
    beam_distance: f64,
    world_grid: bool,
    world_chunk_grid: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            enabled: true,
            corner: Corner::TopLeft,
            size: 64.0,
            zoom: 1,
            rotate: false,
            round: false,
            death_points: 3,
            relief: true,
            opacity: 255,
            frame: true,
            cardinal_letters: true,
            chunk_grid: false,
            coordinates: true,
            cross_dimension_coordinates: true,
            biome: true,
            game_time: false,
            light_level: false,
            facing: false,
            info_background: true,
            radar_players: true,
            radar_hostile: true,
            radar_passive: false,
            radar_items: false,
            radar_range: 48.0,
            radar_names: true,
            waypoint_names: false,
            waypoint_beams: true,
            beam_distance: 512.0,
            world_grid: true,
            world_chunk_grid: true,
        }
    }
}

fn parse_settings(text: &str) -> Settings {
    let mut s = Settings::default();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim().trim_matches('"').trim();
        let flag = |old: bool| match value {
            "true" => true,
            "false" => false,
            _ => old,
        };
        match key.trim() {
            "enabled" => s.enabled = flag(s.enabled),
            "rotate" => s.rotate = flag(s.rotate),
            "round" => s.round = flag(s.round),
            "coordinates" => s.coordinates = flag(s.coordinates),
            "relief" => s.relief = flag(s.relief),
            "frame" => s.frame = flag(s.frame),
            "cardinal_letters" => s.cardinal_letters = flag(s.cardinal_letters),
            "chunk_grid" => s.chunk_grid = flag(s.chunk_grid),
            "cross_dimension_coordinates" => s.cross_dimension_coordinates = flag(s.cross_dimension_coordinates),
            "biome" => s.biome = flag(s.biome),
            "game_time" => s.game_time = flag(s.game_time),
            "light_level" => s.light_level = flag(s.light_level),
            "facing" => s.facing = flag(s.facing),
            "info_background" => s.info_background = flag(s.info_background),
            "radar_players" => s.radar_players = flag(s.radar_players),
            "radar_hostile" => s.radar_hostile = flag(s.radar_hostile),
            "radar_passive" => s.radar_passive = flag(s.radar_passive),
            "radar_items" => s.radar_items = flag(s.radar_items),
            "radar_names" => s.radar_names = flag(s.radar_names),
            "waypoint_names" => s.waypoint_names = flag(s.waypoint_names),
            "waypoint_beams" => s.waypoint_beams = flag(s.waypoint_beams),
            "world_grid" => s.world_grid = flag(s.world_grid),
            "world_chunk_grid" => s.world_chunk_grid = flag(s.world_chunk_grid),
            "opacity" => s.opacity = value.parse::<u32>().map_or(s.opacity, |n| n.min(255)),
            "radar_range" => s.radar_range = value.parse::<f64>().map_or(s.radar_range, |n| n.clamp(8.0, 128.0)),
            "beam_distance" => s.beam_distance = value.parse::<f64>().map_or(s.beam_distance, |n| n.clamp(16.0, 4096.0)),
            "size" => s.size = value.parse::<f32>().map_or(s.size, |n| n.clamp(16.0, 256.0)),
            "zoom" => s.zoom = value.parse::<usize>().map_or(s.zoom, |n| n.min(ZOOM_LEVELS.len() - 1)),
            "death_points" => s.death_points = value.parse::<usize>().map_or(s.death_points, |n| n.min(20)),
            "corner" => {
                s.corner = match value {
                    "top_left" => Corner::TopLeft,
                    "top_right" => Corner::TopRight,
                    "bottom_left" => Corner::BottomLeft,
                    "bottom_right" => Corner::BottomRight,
                    _ => s.corner,
                }
            }
            _ => {}
        }
    }
    s
}

/// A short line written into a fixed buffer, so drawing allocates nothing.
struct Buf {
    bytes: [u8; 64],
    len: usize,
}

impl Buf {
    fn new() -> Self {
        Buf { bytes: [0; 64], len: 0 }
    }
    fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl std::fmt::Write for Buf {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let end = self.len + s.len();
        if end > self.bytes.len() {
            return Err(std::fmt::Error);
        }
        self.bytes[self.len..end].copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// What the shared image holds now.
#[derive(Clone, Copy, PartialEq)]
enum Image {
    Nothing,
    Minimap(View),
    WorldMap { view: View, w: usize, h: usize },
}

/// What a radar dot is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DotKind {
    Player,
    Hostile,
    Passive,
    Item,
}

impl DotKind {
    fn colour(self) -> u32 {
        match self {
            DotKind::Player => 0xFFFF_FFFF,
            DotKind::Hostile => 0xFFFF_4040,
            DotKind::Passive => 0xFF60_E060,
            DotKind::Item => 0xFFFF_E040,
        }
    }
}

/// Someone or something near the player, read every few ticks.
struct Dot {
    x: f64,
    z: f64,
    kind: DotKind,
    name: Option<String>,
    /// A player's UUID, from the tab list, for their head.
    uuid: Option<u128>,
}

/// A player's head (8 × 8, with its hat), then their name when given: the game draws the head
/// with the skin, as text.
fn head_text(uuid: u128, name: Option<&str>) -> mod_api::Text {
    let mut profile = mod_api::text::TextProfile::default();
    profile.id = Some([(uuid >> 64) as u64, uuid as u64]);
    profile.name = name.map(str::to_owned);
    let head = mod_api::Text::new(mod_api::text::TextContent::Object(mod_api::text::TextObject::Player {
        profile,
        hat: true,
        fallback: None,
    }));
    let text = mod_api::Text::literal("").append(head);
    match name {
        Some(n) => text.append(mod_api::Text::literal(format!(" {n}"))),
        None => text,
    }
}

/// Draws the players' heads (and names) centred on their positions: `at` gives each dot's
/// place in GUI pixels, or None to leave it out.
fn draw_heads(
    draw: &mut dyn mod_api::DrawContext,
    radar: &[Dot],
    names: bool,
    mut at: impl FnMut(&Dot) -> Option<(f32, f32)>,
) {
    let mut paint = Vec::new();
    for dot in radar.iter().filter(|d| d.kind == DotKind::Player) {
        let (Some(uuid), Some((x, y))) = (dot.uuid, at(dot)) else { continue };
        let name = if names { dot.name.as_deref() } else { None };
        paint.push(mod_api::GuiDraw::Text {
            text: head_text(uuid, name),
            x: (x - 4.0).round() as i32,
            y: (y - 4.0).round() as i32,
            color: 0xFFFF_FFFF,
            shadow: true,
        });
    }
    if !paint.is_empty() {
        let _ = draw.gui_paint(&paint);
    }
}

/// Monsters by id, for when the client does not know a type's category.
const HOSTILE: [&str; 34] = [
    "zombie", "husk", "drowned", "zombie_villager", "skeleton", "stray", "bogged", "wither_skeleton", "creeper",
    "spider", "cave_spider", "enderman", "endermite", "silverfish", "witch", "slime", "magma_cube", "phantom",
    "pillager", "vindicator", "evoker", "illusioner", "ravager", "vex", "blaze", "ghast", "guardian",
    "elder_guardian", "shulker", "warden", "breeze", "piglin_brute", "zoglin", "hoglin",
];

/// `minecraft:plains` → `Plains`, through the game's translation when there is one.
fn biome_name(host: &dyn ClientHost, id: &str) -> String {
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
    host.translate(&format!("biome.{ns}.{path}")).unwrap_or_else(|| {
        path.split('_')
            .map(|w| {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join(" ")
    })
}

/// The eight-point direction for a Minecraft yaw.
fn facing(yaw: f32) -> &'static str {
    const NAMES: [&str; 8] = ["S", "SW", "W", "NW", "N", "NE", "E", "SE"];
    let i = ((yaw.rem_euclid(360.0) + 22.5) / 45.0) as usize % 8;
    NAMES[i]
}

/// The menu's tabs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Waypoints,
    Options,
}

/// The menu screen while it is open.
struct Menu {
    tab: Tab,
    /// Rows scrolled past.
    scroll: usize,
    /// The screen's size in GUI pixels, as last drawn.
    size: (f32, f32),
}

/// What a click on a menu button does.
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Tab(Tab),
    Close,
    Option(usize),
    Visible(u64),
    Delete(u64),
    DeleteDeaths,
}

/// One setting the menu changes: its key in the settings file and its label.
enum Opt {
    Flag(&'static str, &'static str),
    /// Values to go through, with their labels.
    Pick(&'static str, &'static str, &'static [(&'static str, &'static str)]),
}

const OPTIONS: [Opt; 30] = [
    Opt::Flag("enabled", "Minimap"),
    Opt::Pick("zoom", "Zoom", &[("0", "x0.5"), ("1", "x1"), ("2", "x2"), ("3", "x3"), ("4", "x4"), ("5", "x6")]),
    Opt::Pick("corner", "Coin", &[("top_left", "haut gauche"), ("top_right", "haut droite"), ("bottom_left", "bas gauche"), ("bottom_right", "bas droite")]),
    Opt::Pick("size", "Taille", &[("48", "48"), ("64", "64"), ("80", "80"), ("96", "96"), ("128", "128")]),
    Opt::Flag("rotate", "Tourne avec toi"),
    Opt::Flag("round", "Ronde"),
    Opt::Flag("relief", "Relief"),
    Opt::Pick("opacity", "Opacité", &[("255", "100 %"), ("192", "75 %"), ("128", "50 %"), ("64", "25 %")]),
    Opt::Flag("frame", "Cadre"),
    Opt::Flag("cardinal_letters", "Lettres N S E O"),
    Opt::Flag("chunk_grid", "Grille des chunks"),
    Opt::Flag("coordinates", "Coordonnées"),
    Opt::Flag("cross_dimension_coordinates", "Coord. Nether/Overworld"),
    Opt::Flag("biome", "Biome"),
    Opt::Flag("game_time", "Heure du jeu"),
    Opt::Flag("light_level", "Niveau de lumière"),
    Opt::Flag("facing", "Direction"),
    Opt::Flag("info_background", "Fond des lignes"),
    Opt::Flag("radar_players", "Radar : joueurs"),
    Opt::Flag("radar_hostile", "Radar : monstres"),
    Opt::Flag("radar_passive", "Radar : animaux"),
    Opt::Flag("radar_items", "Radar : objets"),
    Opt::Pick("radar_range", "Portée du radar", &[("16", "16"), ("32", "32"), ("48", "48"), ("64", "64"), ("96", "96"), ("128", "128")]),
    Opt::Flag("radar_names", "Noms des joueurs"),
    Opt::Flag("waypoint_names", "Noms des waypoints"),
    Opt::Flag("waypoint_beams", "Faisceaux"),
    Opt::Pick("beam_distance", "Distance faisceaux", &[("128", "128"), ("256", "256"), ("512", "512"), ("1024", "1024"), ("2048", "2048")]),
    Opt::Flag("world_grid", "Carte : grille"),
    Opt::Flag("world_chunk_grid", "Carte : chunks"),
    Opt::Pick("death_points", "Points de mort", &[("0", "0"), ("1", "1"), ("3", "3"), ("5", "5"), ("10", "10")]),
];

/// A setting's value as the settings file writes it.
fn raw_value(s: &Settings, key: &str) -> String {
    let flag = |b: bool| if b { "true" } else { "false" }.to_owned();
    match key {
        "enabled" => flag(s.enabled),
        "rotate" => flag(s.rotate),
        "round" => flag(s.round),
        "relief" => flag(s.relief),
        "frame" => flag(s.frame),
        "cardinal_letters" => flag(s.cardinal_letters),
        "chunk_grid" => flag(s.chunk_grid),
        "coordinates" => flag(s.coordinates),
        "cross_dimension_coordinates" => flag(s.cross_dimension_coordinates),
        "biome" => flag(s.biome),
        "game_time" => flag(s.game_time),
        "light_level" => flag(s.light_level),
        "facing" => flag(s.facing),
        "info_background" => flag(s.info_background),
        "radar_players" => flag(s.radar_players),
        "radar_hostile" => flag(s.radar_hostile),
        "radar_passive" => flag(s.radar_passive),
        "radar_items" => flag(s.radar_items),
        "radar_names" => flag(s.radar_names),
        "waypoint_names" => flag(s.waypoint_names),
        "waypoint_beams" => flag(s.waypoint_beams),
        "world_grid" => flag(s.world_grid),
        "world_chunk_grid" => flag(s.world_chunk_grid),
        "corner" => match s.corner {
            Corner::TopLeft => "\"top_left\"",
            Corner::TopRight => "\"top_right\"",
            Corner::BottomLeft => "\"bottom_left\"",
            Corner::BottomRight => "\"bottom_right\"",
        }
        .to_owned(),
        "size" => format!("{}", s.size as u32),
        "zoom" => format!("{}", s.zoom),
        "opacity" => format!("{}", s.opacity),
        "radar_range" => format!("{}", s.radar_range as u32),
        "beam_distance" => format!("{}", s.beam_distance as u32),
        "death_points" => format!("{}", s.death_points),
        _ => String::new(),
    }
}

/// The settings file with `s`'s values, keeping the default file's comments.
fn settings_text(s: &Settings) -> String {
    let mut out = String::with_capacity(DEFAULT_CONFIG.len() + 64);
    for line in DEFAULT_CONFIG.lines() {
        let key = line.split_once('=').map(|(k, _)| k.trim()).filter(|k| !k.starts_with('#') && !k.is_empty());
        match key.map(|k| (k, raw_value(s, k))) {
            Some((k, v)) if !v.is_empty() => {
                out.push_str(k);
                out.push_str(" = ");
                out.push_str(&v);
            }
            _ => out.push_str(line),
        }
        out.push('\n');
    }
    out
}

/// The label of option `i` with its current value: `Relief : oui`.
fn option_label(s: &Settings, i: usize) -> String {
    match &OPTIONS[i] {
        Opt::Flag(key, label) => format!("{label} : {}", if raw_value(s, key) == "true" { "oui" } else { "non" }),
        Opt::Pick(key, label, values) => {
            let raw = raw_value(s, key);
            let raw = raw.trim_matches('"');
            let shown = values.iter().find(|(v, _)| *v == raw).map_or(raw, |(_, l)| l);
            format!("{label} : {shown}")
        }
    }
}

/// The settings with option `i` changed to its next value, through the file's own parser.
fn option_next(s: &Settings, i: usize) -> Settings {
    let (key, next) = match &OPTIONS[i] {
        Opt::Flag(key, _) => (*key, if raw_value(s, key) == "true" { "false" } else { "true" }.to_owned()),
        Opt::Pick(key, _, values) => {
            let raw = raw_value(s, key);
            let raw = raw.trim_matches('"').to_owned();
            let at = values.iter().position(|(v, _)| *v == raw).map_or(0, |i| (i + 1) % values.len());
            (*key, values[at].0.to_owned())
        }
    };
    parse_settings(&format!("{}\n{key} = \"{next}\"\n", settings_text(s)))
}

/// The menu's buttons: where each is, its label, what it does and whether it is active.
/// Drawing and clicking both use it, so they always agree.
fn menu_layout(st: &MapState, menu: &Menu, w: f32, h: f32) -> Vec<([f32; 4], String, Action, bool)> {
    let mut out = Vec::new();
    let (left, panel, top, row, rows_fit) = menu_geometry(w, h);
    out.push(([left, 6.0, 100.0, 20.0], "Waypoints".to_owned(), Action::Tab(Tab::Waypoints), menu.tab != Tab::Waypoints));
    out.push(([left + 104.0, 6.0, 100.0, 20.0], "Options".to_owned(), Action::Tab(Tab::Options), menu.tab != Tab::Options));
    out.push(([left + panel - 60.0, 6.0, 60.0, 20.0], "Fermer".to_owned(), Action::Close, true));
    match menu.tab {
        Tab::Waypoints => {
            let count = st.store.all().len();
            for (n, wp) in st.store.all().iter().enumerate().skip(menu.scroll).take(rows_fit.saturating_sub(1)) {
                let y = top + (n - menu.scroll) as f32 * row;
                let shown = if wp.visible { "Masquer" } else { "Afficher" };
                out.push(([left + panel - 128.0, y, 62.0, 20.0], shown.to_owned(), Action::Visible(wp.id), true));
                out.push(([left + panel - 62.0, y, 62.0, 20.0], "Supprimer".to_owned(), Action::Delete(wp.id), true));
            }
            let y = top + count.saturating_sub(menu.scroll).min(rows_fit.saturating_sub(1)) as f32 * row;
            let deaths = st.store.all().iter().any(|w| w.kind == WaypointKind::Death);
            out.push(([left, y + 4.0, 200.0, 20.0], "Supprimer les points de mort".to_owned(), Action::DeleteDeaths, deaths));
        }
        Tab::Options => {
            let col = (panel - 4.0) / 2.0;
            for i in (menu.scroll * 2)..OPTIONS.len() {
                let r = i / 2 - menu.scroll;
                if r >= rows_fit {
                    break;
                }
                let x = left + if i % 2 == 0 { 0.0 } else { col + 4.0 };
                out.push(([x, top + r as f32 * row, col, 20.0], option_label(&st.settings, i), Action::Option(i), true));
            }
        }
    }
    out
}

/// The menu's panel: its left edge, width, first row's top, row height and rows that fit.
fn menu_geometry(w: f32, h: f32) -> (f32, f32, f32, f32, usize) {
    let panel = (w - 20.0).min(340.0);
    let (top, row) = (34.0, 22.0);
    let rows_fit = (((h - top - 4.0) / row).floor() as usize).max(1);
    ((w - panel) / 2.0, panel, top, row, rows_fit)
}

fn inside_rect(r: [f32; 4], p: (f32, f32)) -> bool {
    p.0 >= r[0] && p.0 < r[0] + r[2] && p.1 >= r[1] && p.1 < r[1] + r[3]
}

/// What a click on menu button `action` does.
fn menu_action(host: &dyn ClientHost, st: &mut MapState, action: Action) {
    match action {
        Action::Tab(tab) => {
            if let Some(menu) = st.menu.as_mut() {
                menu.tab = tab;
                menu.scroll = 0;
            }
        }
        Action::Close => st.close_screen = true,
        Action::Option(i) => {
            let next = option_next(&st.settings, i);
            st.settings = next;
            st.zoom = next.zoom;
            st.shown = next.enabled;
            st.image = Image::Nothing;
            let saved = ConfigPath::new(SETTINGS_FILE)
                .map_err(|e| format!("{e:?}"))
                .and_then(|path| host.config_files().write(&path, settings_text(&next).as_bytes()).map_err(|e| format!("{e:?}")));
            if let Err(e) = saved {
                st.notice(format!("Settings not saved: {e}"));
            }
        }
        Action::Visible(id) => {
            if let Some(wp) = st.store.get_mut(id) {
                wp.visible = !wp.visible;
                st.dirty = true;
            }
        }
        Action::Delete(id) => {
            if st.store.remove(id).is_some() {
                st.dirty = true;
            }
        }
        Action::DeleteDeaths => {
            let deaths: Vec<u64> = st.store.all().iter().filter(|w| w.kind == WaypointKind::Death).map(|w| w.id).collect();
            for id in deaths {
                st.store.remove(id);
                st.dirty = true;
            }
        }
    }
}

/// The world map screen while it is open.
struct WorldMap {
    centre: (f64, f64),
    blocks_per_pixel: f64,
    /// The screen's size in GUI pixels, as last drawn.
    size: (usize, usize),
    mouse: (f32, f32),
}

struct MapState {
    /// The settings file's values; `zoom` and `shown` are what the keys changed since.
    settings: Settings,
    zoom: usize,
    shown: bool,
    /// The world or server, its waypoints and their file.
    world: Option<WorldKey>,
    file: Option<ConfigPath>,
    store: WaypointStore,
    dirty: bool,
    /// Explored tiles of this world and dimension, and where they are kept.
    tiles: TileStore,
    tiles_folder: Option<String>,
    regions_tried: HashMap<(i32, i32), ()>,
    scanned: HashMap<(i32, i32), u64>,
    tick: u64,
    tiles_changed: bool,
    last_save: Instant,
    /// The player.
    pos: BlockPos,
    exact: [f64; 3],
    yaw: f32,
    dimension: String,
    alive: bool,
    /// Rows Horizon keeps free for the effect icons at the top right.
    effect_rows: f32,
    notice: Option<(String, Instant)>,
    /// The shared image and what it shows.
    pixels: Vec<u8>,
    image: Image,
    world_map: Option<WorldMap>,
    /// The radar's dots and the lines under the minimap, read every few ticks.
    radar: Vec<Dot>,
    info: Vec<String>,
    menu: Option<Menu>,
    /// A click asked to close the screen (done on the next tick, which may close it).
    close_screen: bool,
    /// The waypoint beams of this frame, reusing their buffer.
    beams: Vec<WorldLine>,
}

impl MapState {
    fn notice(&mut self, text: String) {
        self.notice = Some((text, Instant::now()));
    }

    fn minimap_bpp(&self) -> f64 {
        ZOOM_LEVELS[self.zoom.min(ZOOM_LEVELS.len() - 1)]
    }

    fn minimap_view(&self) -> View {
        View {
            x: self.exact[0],
            z: self.exact[2],
            blocks_per_pixel: self.minimap_bpp(),
            rotate: self.settings.rotate,
            yaw: self.yaw,
            round: self.settings.round,
            // A square map's border is drawn around it; a round one needs its rim in the picture.
            outline: self.settings.round,
            relief: self.settings.relief,
        }
    }

    /// GUI pixels the minimap picture spans: wider than the map when square.
    fn minimap_span(&self) -> f32 {
        if self.settings.round { self.settings.size } else { self.settings.size * SQUARE_MARGIN }
    }
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The world or server the player is in.
fn world_key(host: &dyn ClientHost) -> Option<WorldKey> {
    let server = host.client_session().client_server()?;
    if server.integrated_local {
        let name = server.save_folder.or(server.name)?;
        Some(WorldKey::Singleplayer(name))
    } else {
        Some(WorldKey::Server(server.address?))
    }
}

/// A folder name for a dimension id: `minecraft:the_nether` → `minecraft_the_nether`.
fn dimension_folder(dim: &str) -> String {
    dim.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect()
}

fn region_path(folder: &str, rx: i32, rz: i32) -> Option<ConfigPath> {
    ConfigPath::new(&format!("{folder}/r.{rx}.{rz}.bin")).ok()
}

struct Mod {
    state: Mutex<MapState>,
}

impl Default for Mod {
    fn default() -> Self {
        let settings = Settings::default();
        Mod {
            state: Mutex::new(MapState {
                settings,
                zoom: settings.zoom,
                shown: settings.enabled,
                world: None,
                file: None,
                store: WaypointStore::new(),
                dirty: false,
                tiles: TileStore::new(),
                tiles_folder: None,
                regions_tried: HashMap::new(),
                scanned: HashMap::new(),
                // Starts high so "read N ticks ago" never needs a tick before zero.
                tick: TICK_START,
                tiles_changed: false,
                last_save: Instant::now(),
                pos: BlockPos::default(),
                exact: [0.0; 3],
                yaw: 0.0,
                dimension: String::new(),
                alive: true,
                effect_rows: 0.0,
                notice: None,
                pixels: Vec::new(),
                image: Image::Nothing,
                world_map: None,
                radar: Vec::new(),
                info: Vec::new(),
                menu: None,
                close_screen: false,
                beams: Vec::new(),
            }),
        }
    }
}

impl Mod {
    fn load_settings(&self, mod_id: &str, text: &str) {
        if mod_id != MOD_ID {
            return;
        }
        if let Ok(mut st) = self.state.lock() {
            let s = parse_settings(text);
            st.settings = s;
            st.zoom = s.zoom;
            st.shown = s.enabled;
            st.image = Image::Nothing;
        }
    }
}

/// Writes the explored regions changed since the last save.
fn save_tiles(host: &dyn ClientHost, st: &mut MapState) {
    let Some(folder) = st.tiles_folder.clone() else { return };
    for (rx, rz) in st.tiles.take_dirty() {
        let bytes = st.tiles.region_bytes(rx, rz);
        if let Some(path) = region_path(&folder, rx, rz) {
            if let Err(e) = host.data_files().write(&path, &bytes) {
                st.notice(format!("Map not saved: {e:?}"));
            }
        }
    }
    st.last_save = Instant::now();
}

/// Reads the saved regions around chunk (`cx`, `cz`) once each.
fn load_regions_around(host: &dyn ClientHost, st: &mut MapState, cx: i32, cz: i32, radius: i32) {
    let Some(folder) = st.tiles_folder.clone() else { return };
    let (rx0, rz0) = (region_of(cx - radius), region_of(cz - radius));
    let (rx1, rz1) = (region_of(cx + radius), region_of(cz + radius));
    for rx in rx0..=rx1 {
        for rz in rz0..=rz1 {
            if st.regions_tried.insert((rx, rz), ()).is_some() {
                continue;
            }
            let Some(path) = region_path(&folder, rx, rz) else { continue };
            if let Ok(bytes) = host.data_files().read(&path) {
                if st.tiles.load_region(rx, rz, &bytes) {
                    st.tiles_changed = true;
                }
            }
        }
    }
}

/// Reads one chunk's surface into a tile. None when the client does not hold the chunk.
fn scan_chunk(host: &dyn ClientHost, cx: i32, cz: i32) -> Option<Tile> {
    let level = host.local_player()?.entity().level(host)?;
    let mut columns = [(0i32, 0i32); 256];
    for (i, c) in columns.iter_mut().enumerate() {
        let i = i as i32;
        *c = (cx * CHUNK + i % CHUNK, cz * CHUNK + i / CHUNK);
    }
    let surface = host.client_surface_heights(&columns, Heightmap::WorldSurface).ok()?;
    let floor = host.client_surface_heights(&columns, Heightmap::OceanFloor).ok()?;
    if surface.iter().all(Option::is_none) {
        return None;
    }
    let facts = host.block_states();
    let mut tile = Tile::default();
    for (i, &(x, z)) in columns.iter().enumerate() {
        let Some(top) = surface[i] else { continue };
        // The first block with a map colour, down from the surface (glass and the like have none).
        let mut y = top - 1;
        let mut color = 0;
        for _ in 0..4 {
            color = level.block_state(host, [x, y, z]).and_then(|s| facts.map_color(s)).unwrap_or(0);
            if color != 0 {
                break;
            }
            y -= 1;
        }
        if color == 0 {
            continue;
        }
        tile.color[i] = color;
        tile.height[i] = i16::try_from(y + 1).unwrap_or(0);
        if color == WATER {
            let bottom = floor[i].unwrap_or(top);
            tile.depth[i] = u8::try_from((top - bottom).clamp(0, 255)).unwrap_or(0);
        }
    }
    Some(tile)
}

/// The next chunks to read: unread ones near the player first, then the oldest reads.
fn chunks_to_scan(st: &MapState, pcx: i32, pcz: i32) -> Vec<(i32, i32)> {
    let mut picked: Vec<((i32, i32), u64, i32)> = Vec::new();
    for dz in -SCAN_RADIUS..=SCAN_RADIUS {
        for dx in -SCAN_RADIUS..=SCAN_RADIUS {
            let c = (pcx + dx, pcz + dz);
            let last = st.scanned.get(&c).copied();
            if last.is_some_and(|t| st.tick.saturating_sub(t) < RESCAN_TICKS) {
                continue;
            }
            picked.push((c, last.unwrap_or(0), dx * dx + dz * dz));
        }
    }
    picked.sort_by_key(|&(_, last, d)| (last, d));
    picked.into_iter().take(SCAN_PER_TICK).map(|(c, _, _)| c).collect()
}

/// Top-left corner of the minimap in the GUI: where Horizon places its own minimap, first in
/// its corner, below the effect icons' rows at the top right.
fn map_origin(corner: Corner, size: f32, [w, h]: [f32; 2], effect_rows: f32) -> (f32, f32) {
    let x = match corner {
        Corner::TopLeft | Corner::BottomLeft => MARGIN,
        _ => w - MARGIN - size,
    };
    let y = match corner {
        Corner::TopLeft => MARGIN,
        Corner::TopRight => effect_rows + MARGIN,
        _ => h - MARGIN - size,
    };
    (x, y)
}

/// The player's arrow at (`cx`, `cy`), pointing `angle` degrees clockwise from up.
fn draw_arrow(draw: &mut dyn mod_api::DrawContext, cx: f32, cy: f32, angle: f32, scale: f32) {
    let (s, c) = angle.to_radians().sin_cos();
    let p = |dx: f32, dy: f32| [cx + (dx * c - dy * s) * scale, cy + (dx * s + dy * c) * scale];
    // Black outline, then the white arrow.
    draw.quad([p(0.0, -5.0), p(4.0, 4.0), p(0.0, 2.0), p(-4.0, 4.0)], 0xFF00_0000);
    draw.quad([p(0.0, -3.6), p(2.8, 3.0), p(0.0, 1.4), p(-2.8, 3.0)], 0xFFFF_FFFF);
}

/// Waypoint markers over a map: `to_screen` turns a world position into GUI pixels, and
/// `clamp` keeps it inside the map (true when it had to move it).
fn draw_waypoints(
    draw: &mut dyn mod_api::DrawContext,
    st: &MapState,
    names: bool,
    mut to_screen: impl FnMut(f64, f64) -> (f32, f32, bool),
) {
    for w in st.store.visible_in(&st.dimension) {
        let (px, py, on_rim) = to_screen(f64::from(w.pos.x) + 0.5, f64::from(w.pos.z) + 0.5);
        let colour = 0xFF00_0000 | (w.color & 0x00FF_FFFF);
        let size = if on_rim { 3.0 } else { 5.0 };
        draw.fill([px - size / 2.0 - 1.0, py - size / 2.0 - 1.0, size + 2.0, size + 2.0], 0xFF00_0000);
        draw.fill([px - size / 2.0, py - size / 2.0, size, size], colour);
        if !on_rim {
            let label = if names { w.name.as_str() } else { w.initials.as_str() };
            let tw = draw.text_width(label);
            draw.text(label, [px - tw / 2.0, py - 11.0], colour, true);
        }
    }
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        for (id, key) in KEYS {
            r.register_key_mapping(
                KeyRegistration::new(id, key)
                    .label(&format!("key.minimap_plus.{id}"))
                    .category("key.categories.minimap_plus")
                    .context(KeyConflictContext::InGame),
            );
        }
    }

    fn register_configs(&self, _host: HostSide, event: &mut RegisterConfigsEvent<'_>) {
        event.configs.push(Config::new(MOD_ID, ConfigKind::Client, DEFAULT_CONFIG));
    }

    fn config_loading(&self, _host: HostSide, event: &mut ConfigLoadingEvent<'_>) {
        self.load_settings(&event.config.mod_id, &event.config.text);
    }

    fn config_reloading(&self, _host: HostSide, event: &mut ConfigReloadingEvent<'_>) {
        self.load_settings(&event.config.mod_id, &event.config.text);
    }

    /// Keeps Horizon's minimap place in the corner, so the other corner widgets stack below;
    /// this mod draws its own map over it.
    fn minimap(&self, _host: &dyn ClientHost, _event: &mut MinimapEvent) -> Option<Minimap> {
        let st = self.state.lock().ok()?;
        if !st.shown {
            return None;
        }
        Some(Minimap {
            corner: st.settings.corner,
            size: st.settings.size,
            blocks_per_pixel: 4.0,
            rotate: false,
            round: st.settings.round,
        })
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        let mut clicks = [0u32; KEYS.len()];
        for (i, (id, _)) in KEYS.iter().enumerate() {
            while host.consume_click(MOD_ID, id) {
                clicks[i] += 1;
            }
        }
        if clicks[0] > 0 {
            if host.mod_screen_open(MOD_ID) {
                if let Ok(mut st) = self.state.lock() {
                    st.menu = None;
                    let centre = (st.exact[0], st.exact[2]);
                    st.world_map =
                        Some(WorldMap { centre, blocks_per_pixel: 1.0, size: (0, 0), mouse: (0.0, 0.0) });
                }
            }
        }
        if clicks[5] > 0 && host.mod_screen() != Some(MOD_ID) && host.mod_screen_open(MOD_ID) {
            if let Ok(mut st) = self.state.lock() {
                st.world_map = None;
                st.menu = Some(Menu { tab: Tab::Waypoints, scroll: 0, size: (0.0, 0.0) });
            }
        }
        if self.state.lock().is_ok_and(|mut st| std::mem::take(&mut st.close_screen)) {
            host.mod_screen_close(MOD_ID);
        }
        let open = host.mod_screen() == Some(MOD_ID);
        let upload = {
            let host_ro: &dyn ClientHost = &*host;
            let Ok(mut st) = self.state.lock() else { return };
            st.tick += 1;
            if !open && st.world_map.take().is_some() {
                st.image = Image::Nothing;
            }
            if !open {
                st.menu = None;
            }

            // The world's waypoints, loaded when the world changes.
            let world = world_key(host_ro);
            if world != st.world {
                if let (true, Some(file)) = (st.dirty, st.file.as_ref()) {
                    let _ = host_ro.config_files().write(file, st.store.to_toml().as_bytes());
                }
                st.file = world.as_ref().and_then(|w| ConfigPath::new(&format!("{MOD_ID}/{}.toml", w.folder_name())).ok());
                st.store = st
                    .file
                    .as_ref()
                    .and_then(|f| host_ro.config_files().read(f).ok())
                    .and_then(|b| String::from_utf8(b).ok())
                    .and_then(|t| WaypointStore::from_toml(&t).ok())
                    .unwrap_or_else(WaypointStore::new);
                st.world = world;
                st.dirty = false;
            }

            let Some(player) = host_ro.local_player() else { return };
            let entity = player.entity();
            let living = LivingRef::new(entity);
            if let Some(p) = entity.position(host_ro) {
                st.exact = p;
                st.pos = BlockPos { x: p[0].floor() as i32, y: p[1].floor() as i32, z: p[2].floor() as i32 };
            }
            st.yaw = entity.rotation(host_ro).map_or(st.yaw, |r| r[0]);
            let dimension = player.dimension(host_ro).map(|d| d.to_string()).unwrap_or_default();

            // Explored tiles: one store per world and dimension.
            let folder = st.world.as_ref().map(|w| format!("{}/{}", w.folder_name(), dimension_folder(&dimension)));
            if folder != st.tiles_folder || dimension != st.dimension {
                save_tiles(host_ro, &mut st);
                st.tiles = TileStore::new();
                st.regions_tried.clear();
                st.scanned.clear();
                st.tiles_folder = folder;
                st.dimension = dimension.clone();
                st.tiles_changed = true;
            }
            let ((pcx, _), (pcz, _)) = (split(st.pos.x), split(st.pos.z));
            load_regions_around(host_ro, &mut st, pcx, pcz, 16);
            for (cx, cz) in chunks_to_scan(&st, pcx, pcz) {
                let tick = st.tick;
                match scan_chunk(host_ro, cx, cz) {
                    Some(tile) => {
                        st.scanned.insert((cx, cz), tick);
                        if st.tiles.put(cx, cz, tile) {
                            st.tiles_changed = true;
                        }
                    }
                    // Not received yet (after a teleport, at the edge of the view): try again soon.
                    None => {
                        st.scanned.insert((cx, cz), tick.saturating_sub(RESCAN_TICKS - RETRY_TICKS));
                    }
                }
            }
            if st.last_save.elapsed().as_secs() >= SAVE_EVERY {
                save_tiles(host_ro, &mut st);
            }

            // Rows Horizon keeps free for the effect icons (25, or 50 with a harmful one).
            let effects = living.effects(host_ro).unwrap_or_default();
            st.effect_rows = if effects.is_empty() || !host_ro.playing() {
                0.0
            } else if effects.iter().any(|e| e.id.category(host_ro) != Some(EffectCategory::Beneficial)) {
                50.0
            } else {
                25.0
            };

            // Radar and the lines under the minimap, every few ticks.
            if st.tick % 4 == 0 {
                let set = st.settings;
                let mut radar = std::mem::take(&mut st.radar);
                radar.clear();
                let wants_radar = set.radar_players || set.radar_hostile || set.radar_passive || set.radar_items;
                if let (true, Some(level)) = (wants_radar, entity.level(host_ro)) {
                    let tab = host_ro.client_session().client_tab_list();
                    let (r, e) = (set.radar_range, st.exact);
                    let found = level.entities_in(host_ro, [e[0] - r, e[1] - 64.0, e[2] - r], [e[0] + r, e[1] + 64.0, e[2] + r]);
                    for other in found.unwrap_or_default() {
                        if other == entity {
                            continue;
                        }
                        let Some(at) = other.position(host_ro) else { continue };
                        let id = other.kind(host_ro).map(|k| k.id(host_ro)).unwrap_or_default();
                        let path = id.strip_prefix("minecraft:").unwrap_or(&id);
                        let kind = if id == "minecraft:player" {
                            DotKind::Player
                        } else if id == "minecraft:item" {
                            DotKind::Item
                        } else {
                            match other.classification(host_ro) {
                                Some(mod_api::MobCategory::Monster) => DotKind::Hostile,
                                Some(mod_api::MobCategory::Misc) => continue,
                                Some(_) => DotKind::Passive,
                                None if HOSTILE.contains(&path) => DotKind::Hostile,
                                None => DotKind::Passive,
                            }
                        };
                        let wanted = match kind {
                            DotKind::Player => set.radar_players,
                            DotKind::Hostile => set.radar_hostile,
                            DotKind::Passive => set.radar_passive,
                            DotKind::Item => set.radar_items,
                        };
                        if wanted {
                            let name = (kind == DotKind::Player).then(|| other.name(host_ro)).flatten();
                            let uuid = name.as_deref().and_then(|n| {
                                tab.as_ref()?.entries.iter().find(|e| e.name == n).map(|e| e.uuid)
                            });
                            radar.push(Dot { x: at[0], z: at[2], kind, name, uuid });
                        }
                    }
                }
                st.radar = radar;

                let mut info = std::mem::take(&mut st.info);
                info.clear();
                let p = st.pos;
                if set.coordinates {
                    info.push(format!("{}, {}, {}", p.x, p.y, p.z));
                }
                if set.cross_dimension_coordinates {
                    if dimension == "minecraft:overworld" {
                        info.push(format!("Nether: {}, {}", p.x.div_euclid(8), p.z.div_euclid(8)));
                    } else if dimension == "minecraft:the_nether" {
                        info.push(format!("Overworld: {}, {}", p.x * 8, p.z * 8));
                    }
                }
                if let (true, Some(level)) = (set.biome, entity.level(host_ro)) {
                    if let Some(id) = level.client_biome(host_ro, [p.x, p.y, p.z]) {
                        info.push(biome_name(host_ro, &id));
                    }
                }
                if let (true, Some(level)) = (set.game_time, entity.level(host_ro)) {
                    if let Some(t) = level.day_time(host_ro) {
                        // Day time 0 is 06:00.
                        let minutes = ((t.rem_euclid(24_000) + 6_000) % 24_000) * 60 / 1000;
                        info.push(format!("{:02}:{:02}", minutes / 60, minutes % 60));
                    }
                }
                if let (true, Some(level)) = (set.light_level, entity.level(host_ro)) {
                    if let Some(light) = level.brightness(host_ro, mod_api::LightLayer::Block, [p.x, p.y, p.z]) {
                        info.push(format!("Light: {light}"));
                    }
                }
                if set.facing {
                    info.push(facing(st.yaw).to_owned());
                }
                st.info = info;
            }

            // Keys.
            if clicks[4] % 2 == 1 {
                st.shown = !st.shown;
            }
            if clicks[1] > 0 {
                let levels = u32::try_from(ZOOM_LEVELS.len()).unwrap_or(1);
                st.zoom = (st.zoom + usize::try_from(clicks[1] % levels).unwrap_or(0)) % ZOOM_LEVELS.len();
                let label = format!("Zoom x{}", ZOOM_LEVELS[st.zoom]);
                st.notice(label);
            }
            let pos = st.pos;
            for _ in 0..clicks[2] {
                let n = st.store.all().iter().filter(|w| w.kind == WaypointKind::Normal).count() + 1;
                let name = format!("Waypoint {n}");
                st.store.add(Waypoint {
                    id: 0,
                    initials: initials(&name),
                    name: name.clone(),
                    pos,
                    dimension: dimension.clone(),
                    color: PALETTE[n % PALETTE.len()],
                    visible: true,
                    kind: WaypointKind::Normal,
                    created: now_secs(),
                });
                st.dirty = true;
                st.notice(format!("+ {name}"));
            }
            for _ in 0..clicks[3] {
                let nearest = st
                    .store
                    .all()
                    .iter()
                    .filter(|w| w.dimension == dimension && w.pos.distance(pos) <= REMOVE_RADIUS)
                    .min_by(|a, b| a.pos.distance(pos).total_cmp(&b.pos.distance(pos)))
                    .map(|w| w.id);
                if let Some(removed) = nearest.and_then(|id| st.store.remove(id)) {
                    st.dirty = true;
                    st.notice(format!("- {}", removed.name));
                }
            }

            // Death points: health dropping to zero.
            let alive = living.health(host_ro).is_none_or(|hp| hp > 0.0);
            if st.alive && !alive && st.settings.death_points > 0 {
                let keep = st.settings.death_points;
                st.store.record_death("Death", pos, &dimension, now_secs(), keep);
                st.dirty = true;
            }
            st.alive = alive;
            if st.store.reach_temporary(pos, &dimension, 3.0) > 0 {
                st.dirty = true;
            }
            if st.dirty {
                match st.file.as_ref().map(|file| host_ro.config_files().write(file, st.store.to_toml().as_bytes())) {
                    Some(Err(e)) => st.notice(format!("Waypoints not saved: {e:?}")),
                    None => st.notice("Waypoints not saved: no world".to_owned()),
                    Some(Ok(())) => {}
                }
                st.dirty = false;
            }

            // The picture the shared image should hold now.
            let wanted = match st.world_map.as_ref() {
                Some(m) if m.size.0 > 0 => {
                    let view = View {
                        x: m.centre.0,
                        z: m.centre.1,
                        blocks_per_pixel: m.blocks_per_pixel,
                        rotate: false,
                        yaw: 0.0,
                        round: false,
                        outline: false,
                        relief: st.settings.relief,
                    };
                    Some(Image::WorldMap { view, w: m.size.0.min(1024), h: m.size.1.min(1024) })
                }
                Some(_) => None,
                None if st.shown => Some(Image::Minimap(st.minimap_view())),
                None => None,
            };
            let stale = match (wanted, st.image) {
                (Some(Image::Minimap(new)), Image::Minimap(old)) => {
                    // The drawn picture follows the player by shifting, so it is made again only
                    // when the shift would show its edge.
                    let moved = ((new.x - old.x).abs().max((new.z - old.z).abs())) >= 4.0 * new.blocks_per_pixel;
                    moved || new.blocks_per_pixel != old.blocks_per_pixel || (new.rotate && (new.yaw - old.yaw).abs() >= 1.0)
                }
                (Some(new), old) => new != old,
                (None, _) => false,
            };
            match wanted {
                Some(image) if stale || st.tiles_changed => {
                    st.tiles_changed = false;
                    let mut pixels = std::mem::take(&mut st.pixels);
                    let (w, h) = match image {
                        Image::Minimap(view) => {
                            render(&st.tiles, &view, MINIMAP_PX, MINIMAP_PX, &mut pixels);
                            (MINIMAP_PX, MINIMAP_PX)
                        }
                        Image::WorldMap { view, w, h } => {
                            render(&st.tiles, &view, w, h, &mut pixels);
                            (w, h)
                        }
                        Image::Nothing => (0, 0),
                    };
                    st.pixels = pixels;
                    st.image = image;
                    Some((w, h))
                }
                _ => None,
            }
        };
        if let Some((w, h)) = upload {
            if let Ok(st) = self.state.lock() {
                let _ = host.mod_image(u32::try_from(w).unwrap_or(0), u32::try_from(h).unwrap_or(0), &st.pixels);
            }
        }
    }

    fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        let Ok(st) = self.state.lock() else { return };
        if !st.shown || st.world_map.is_some() || !host.native_corner_shown(st.settings.corner) {
            return;
        }
        let Image::Minimap(view) = st.image else { return };
        let s = st.settings;
        let draw = &mut *event.draw;
        let (x, y) = map_origin(s.corner, s.size, draw.size(), st.effect_rows);
        let px = MINIMAP_PX as f32;
        // Xaero-like frame: a dark border around the picture.
        if s.frame && !s.round {
            draw.fill([x - 1.0, y - 1.0, s.size + 2.0, s.size + 2.0], 0xC000_0000);
        }
        let tint = (s.opacity < 255).then(|| (s.opacity << 24) | 0x00FF_FFFF);
        // The picture, shifted by what the player moved since it was drawn.
        let span = st.minimap_span();
        let scale = span / px;
        let pad = (span - s.size) / 2.0;
        let (ox, oy) = view.to_pixel(st.exact[0], st.exact[2], f64::from(px), f64::from(px));
        let shift = ((ox as f32 - px / 2.0) * scale, (oy as f32 - px / 2.0) * scale);
        let _ = draw.push_clip([x, y, s.size, s.size]);
        draw.sprite(MOD_IMAGE, [0.0, 0.0, px, px], [x - pad - shift.0, y - pad - shift.1, span, span], tint);
        let centre = (x + s.size / 2.0, y + s.size / 2.0);
        let radius = f64::from(s.size / 2.0 - 3.0);
        let shape = if s.round { Shape::Circle } else { Shape::Square };
        let pixels_per_block = f64::from(scale) / view.blocks_per_pixel;
        let to_map = |wx: f64, wz: f64| world_to_map(wx - st.exact[0], wz - st.exact[2], st.yaw, s.rotate, pixels_per_block);
        // Chunk lines (north-up maps only: a turned grid would need slanted lines).
        if s.chunk_grid && !s.rotate {
            let half = f64::from(s.size) / 2.0 / pixels_per_block;
            let (x0, z0) = (st.exact[0] - half, st.exact[2] - half);
            let mut gx = (x0 / 16.0).ceil() * 16.0;
            while gx < st.exact[0] + half {
                let (mx, _) = to_map(gx, st.exact[2]);
                draw.fill([centre.0 + mx as f32, y, 1.0, s.size], 0x30FF_FFFF);
                gx += 16.0;
            }
            let mut gz = (z0 / 16.0).ceil() * 16.0;
            while gz < st.exact[2] + half {
                let (_, my) = to_map(st.exact[0], gz);
                draw.fill([x, centre.1 + my as f32, s.size, 1.0], 0x30FF_FFFF);
                gz += 16.0;
            }
        }
        // Radar dots, inside the map only.
        for dot in &st.radar {
            let (mx, my) = to_map(dot.x, dot.z);
            if !hp_waypoints::geometry::inside(mx, my, radius, shape) {
                continue;
            }
            // Players with a known UUID get their head, drawn below.
            if dot.kind == DotKind::Player && dot.uuid.is_some() {
                continue;
            }
            let (dx, dy) = (centre.0 + mx as f32, centre.1 + my as f32);
            draw.fill([dx - 1.5, dy - 1.5, 3.0, 3.0], 0xFF00_0000);
            draw.fill([dx - 1.0, dy - 1.0, 2.0, 2.0], dot.kind.colour());
            if let (true, Some(name)) = (s.radar_names, dot.name.as_deref()) {
                let tw = draw.text_width(name);
                draw.text(name, [dx - tw / 2.0, dy - 10.0], 0xFFFF_FFFF, true);
            }
        }
        draw_heads(draw, &st.radar, s.radar_names, |dot| {
            let (mx, my) = to_map(dot.x, dot.z);
            hp_waypoints::geometry::inside(mx, my, radius - 3.0, shape).then(|| (centre.0 + mx as f32, centre.1 + my as f32))
        });
        draw_waypoints(draw, &st, s.waypoint_names, |wx, wz| {
            let (mx, my) = to_map(wx, wz);
            let (mx, my, rim) = clamp_to_shape(mx, my, radius, shape);
            (centre.0 + mx as f32, centre.1 + my as f32, rim)
        });
        let _ = draw.pop_clip();
        // The player's arrow, and the cardinal letters on a north-up map.
        let arrow = if s.rotate { 0.0 } else { st.yaw + 180.0 };
        draw_arrow(draw, centre.0, centre.1, arrow, (s.size / 64.0).clamp(0.6, 1.5));
        if s.cardinal_letters && s.rotate {
            let (sn, cs) = f64::from(st.yaw).to_radians().sin_cos();
            let reach = s.size / 2.0 - 5.0;
            let (nx, ny) = (-sn as f32, -cs as f32);
            let tw = draw.text_width("N");
            draw.text("N", [centre.0 + nx * reach - tw / 2.0, centre.1 + ny * reach - 4.0], 0xFFFF_5555, true);
        } else if s.cardinal_letters {
            let half = s.size / 2.0;
            for (label, dx, dy, colour) in [
                ("N", 0.0, -half + 6.0, 0xFFFF_5555u32),
                ("S", 0.0, half - 6.0, 0xFFFF_FFFF),
                ("E", half - 5.0, 0.0, 0xFFFF_FFFF),
                ("W", -half + 5.0, 0.0, 0xFFFF_FFFF),
            ] {
                let tw = draw.text_width(label);
                draw.text(label, [centre.0 + dx - tw / 2.0, centre.1 + dy - 4.0], colour, true);
            }
        }

        // The chosen lines (coordinates, biome…) and the last notice, under the map (above it
        // in a bottom corner).
        let notice = st.notice.as_ref().filter(|(_, at)| at.elapsed().as_secs() < NOTICE_SECONDS).map(|(t, _)| t.as_str());
        for line in st.info.iter().map(String::as_str).chain(notice) {
            let tw = draw.text_width(line);
            let bw = s.size.max(tw + 4.0);
            let (bx, by) = event.corners.place(s.corner, bw, 11.0);
            if s.info_background {
                draw.fill([bx, by, bw, 11.0], 0x9000_0000);
            }
            draw.text(line, [bx + (bw - tw) / 2.0, by + 2.0], 0xFFFF_FFFF, true);
        }
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        if host.mod_screen() != Some(MOD_ID) {
            return;
        }
        let Ok(mut st) = self.state.lock() else { return };
        let draw = &mut *event.draw;
        let [w, h] = draw.size();
        let mouse = (event.screen.mouse[0], event.screen.mouse[1]);
        if let Some(menu) = st.menu.as_mut() {
            menu.size = (w, h);
        }
        if let Some(menu) = st.menu.as_ref() {
            draw.fill([0.0, 0.0, w, h], 0xD010_1014);
            let (left, panel, top, row, rows_fit) = menu_geometry(w, h);
            if menu.tab == Tab::Waypoints {
                let all = st.store.all();
                if all.is_empty() {
                    draw.text("Aucun waypoint : K en ajoute un là où tu es.", [left, top + 6.0], 0xFFAA_AAAA, true);
                }
                for (n, wp) in all.iter().enumerate().skip(menu.scroll).take(rows_fit.saturating_sub(1)) {
                    let y = top + (n - menu.scroll) as f32 * row;
                    let colour = 0xFF00_0000 | (wp.color & 0x00FF_FFFF);
                    draw.fill([left, y + 5.0, 9.0, 9.0], 0xFF00_0000);
                    draw.fill([left + 1.0, y + 6.0, 7.0, 7.0], colour);
                    let faded = if wp.visible { 0xFFFF_FFFF } else { 0xFF80_8080 };
                    draw.text(&wp.name, [left + 13.0, y + 2.0], faded, true);
                    let mut detail = Buf::new();
                    if wp.dimension == st.dimension {
                        let d = wp.pos.distance(st.pos);
                        let _ = write!(detail, "{}, {}, {}  ({} m)", wp.pos.x, wp.pos.y, wp.pos.z, d.round() as i64);
                    } else {
                        let dim = wp.dimension.rsplit(':').next().unwrap_or("");
                        let _ = write!(detail, "{}, {}, {}  ({dim})", wp.pos.x, wp.pos.y, wp.pos.z);
                    }
                    draw.text(detail.as_str(), [left + 13.0, y + 11.0], 0xFF90_9090, false);
                }
            }
            let _ = panel;
            for (rect, label, _, active) in menu_layout(&st, menu, w, h) {
                let hover = active && inside_rect(rect, mouse);
                let _ = draw.widget_button(rect, &mod_api::Text::literal(label), active, hover);
            }
            return;
        }
        let Some(map) = st.world_map.as_mut() else { return };
        map.size = (w.max(1.0) as usize, h.max(1.0) as usize);
        map.mouse = mouse;
        let (centre, bpp) = (map.centre, map.blocks_per_pixel);
        draw.fill([0.0, 0.0, w, h], 0xFF10_1014);
        // The picture, shifted by what the view moved since it was drawn.
        if let Image::WorldMap { view, w: iw, h: ih } = st.image {
            let (ox, oy) = view.to_pixel(centre.0, centre.1, iw as f64, ih as f64);
            let k = (view.blocks_per_pixel / bpp) as f32;
            let (dw, dh) = (iw as f32 * k, ih as f32 * k);
            let dx = w / 2.0 - ox as f32 * k;
            let dy = h / 2.0 - oy as f32 * k;
            draw.sprite(MOD_IMAGE, [0.0, 0.0, iw as f32, ih as f32], [dx, dy, dw, dh], None);
        }
        let current = View { x: centre.0, z: centre.1, blocks_per_pixel: bpp, rotate: false, yaw: 0.0, round: false, outline: false, relief: true };
        let (fw, fh) = (f64::from(w), f64::from(h));
        let set = st.settings;
        // Chunk lines when zoomed in, then coordinate lines with their values.
        let (wx0, wz0) = current.to_world(0.0, 0.0, fw, fh);
        let (wx1, wz1) = current.to_world(fw, fh, fw, fh);
        let lines = |step: f64, colour: u32, labels: bool, draw: &mut dyn mod_api::DrawContext| {
            let mut gx = (wx0 / step).ceil() * step;
            while gx <= wx1 {
                let (px, _) = current.to_pixel(gx, wz0, fw, fh);
                draw.fill([px as f32, 12.0, 1.0, h - 24.0], colour);
                if labels {
                    let mut b = Buf::new();
                    let _ = write!(b, "{}", gx as i64);
                    draw.text(b.as_str(), [px as f32 + 2.0, 14.0], 0xC0FF_FFFF, true);
                }
                gx += step;
            }
            let mut gz = (wz0 / step).ceil() * step;
            while gz <= wz1 {
                let (_, py) = current.to_pixel(wx0, gz, fw, fh);
                draw.fill([0.0, py as f32, w, 1.0], colour);
                if labels {
                    let mut b = Buf::new();
                    let _ = write!(b, "{}", gz as i64);
                    draw.text(b.as_str(), [2.0, py as f32 + 2.0], 0xC0FF_FFFF, true);
                }
                gz += step;
            }
        };
        if set.world_chunk_grid && bpp <= 0.5 {
            lines(16.0, 0x20FF_FFFF, false, draw);
        }
        if set.world_grid {
            // The smallest power-of-two step at least 64 pixels apart.
            let mut step = 64.0;
            while step / bpp < 64.0 {
                step *= 2.0;
            }
            lines(step, 0x50FF_FFFF, true, draw);
        }
        // Radar dots; players as their heads with their names.
        for dot in &st.radar {
            if dot.kind == DotKind::Player && dot.uuid.is_some() {
                continue;
            }
            let (px, py) = current.to_pixel(dot.x, dot.z, fw, fh);
            let (px, py) = (px as f32, py as f32);
            draw.fill([px - 2.0, py - 2.0, 4.0, 4.0], 0xFF00_0000);
            draw.fill([px - 1.5, py - 1.5, 3.0, 3.0], dot.kind.colour());
            if let Some(name) = dot.name.as_deref() {
                let tw = draw.text_width(name);
                draw.text(name, [px - tw / 2.0, py - 11.0], 0xFFFF_FFFF, true);
            }
        }
        draw_heads(draw, &st.radar, true, |dot| {
            let (px, py) = current.to_pixel(dot.x, dot.z, fw, fh);
            Some((px as f32, py as f32))
        });
        draw_waypoints(draw, &st, true, |wx, wz| {
            let (px, py) = current.to_pixel(wx, wz, fw, fh);
            (px as f32, py as f32, false)
        });
        let (ppx, ppy) = current.to_pixel(st.exact[0], st.exact[2], fw, fh);
        draw_arrow(draw, ppx as f32, ppy as f32, st.yaw + 180.0, 1.2);
        // Title, the position under the mouse, and the controls.
        let (mx, mz) = current.to_world(f64::from(mouse.0), f64::from(mouse.1), fw, fh);
        let mut line = Buf::new();
        let (bx, bz) = (mx.floor() as i64, mz.floor() as i64);
        match st.tiles.column(bx as i32, bz as i32) {
            Some((_, height, _)) => {
                let _ = write!(line, "X {bx}  Y {}  Z {bz}", i32::from(height) - 1);
            }
            None => {
                let _ = write!(line, "X {bx}  Z {bz}");
            }
        }
        draw.fill([0.0, 0.0, w, 12.0], 0xA000_0000);
        draw.text("Carte du monde", [4.0, 2.0], 0xFFFF_FFFF, true);
        let lw = draw.text_width(line.as_str());
        draw.text(line.as_str(), [w - lw - 4.0, 2.0], 0xFFFF_FF55, true);
        let help = "Glisser : bouger   Molette : zoom   Clic droit : ajouter/supprimer un point   Espace : centrer";
        let hw = draw.text_width(help);
        draw.fill([0.0, h - 12.0, w, 12.0], 0xA000_0000);
        draw.text(help, [(w - hw) / 2.0, h - 10.0], 0xFFAA_AAAA, true);
    }

    /// A beam of light at each waypoint, through walls, so it can be found from afar.
    fn render_level_stage(&self, _host: &dyn ClientHost, event: &mut RenderLevelStageEvent<'_>) {
        if event.stage != RenderLevelStage::AfterLevel {
            return;
        }
        let Ok(mut st) = self.state.lock() else { return };
        if !st.settings.waypoint_beams {
            return;
        }
        let camera = event.view.camera;
        let max = st.settings.beam_distance;
        let mut beams = std::mem::take(&mut st.beams);
        beams.clear();
        for w in st.store.visible_in(&st.dimension) {
            let (x, z) = (f64::from(w.pos.x) + 0.5, f64::from(w.pos.z) + 0.5);
            let d = ((x - camera[0]).powi(2) + (z - camera[2]).powi(2)).sqrt();
            if d > max {
                continue;
            }
            let colour = 0x9000_0000 | (w.color & 0x00FF_FFFF);
            let base = f64::from(w.pos.y);
            beams.push(WorldLine::new([x, base, z], [x, base + 256.0, z], colour, 3.0, WorldDepth::ThroughWalls));
        }
        if !beams.is_empty() {
            let _ = event.draw.lines(&beams);
        }
        st.beams = beams;
    }

    fn screen_mouse_dragged_pre(&self, host: &dyn ClientHost, event: &mut ScreenMouseDraggedPreEvent<'_>) -> Flow {
        if host.mod_screen() != Some(MOD_ID) {
            return Flow::Continue;
        }
        if let Ok(mut st) = self.state.lock() {
            if let Some(map) = st.world_map.as_mut() {
                map.centre.0 -= f64::from(event.delta[0]) * map.blocks_per_pixel;
                map.centre.1 -= f64::from(event.delta[1]) * map.blocks_per_pixel;
            }
        }
        event.cancelled = true;
        Flow::Cancel
    }

    fn screen_mouse_scrolled_pre(&self, host: &dyn ClientHost, event: &mut ScreenMouseScrolledPreEvent<'_>) -> Flow {
        if host.mod_screen() != Some(MOD_ID) {
            return Flow::Continue;
        }
        if let Ok(mut st) = self.state.lock() {
            if let Some(menu) = st.menu.as_mut() {
                menu.scroll = if event.scroll[1] > 0.0 { menu.scroll.saturating_sub(1) } else { menu.scroll + 1 };
                let rows = match menu.tab {
                    Tab::Waypoints => st.store.all().len(),
                    Tab::Options => OPTIONS.len().div_ceil(2),
                };
                if let Some(menu) = st.menu.as_mut() {
                    menu.scroll = menu.scroll.min(rows.saturating_sub(1));
                }
            } else if let Some(map) = st.world_map.as_mut() {
                // Zoom around the mouse: the block under it stays under it.
                let (w, h) = (map.size.0 as f64, map.size.1 as f64);
                let before = View { x: map.centre.0, z: map.centre.1, blocks_per_pixel: map.blocks_per_pixel, rotate: false, yaw: 0.0, round: false, outline: false, relief: true };
                let (mx, mz) = before.to_world(f64::from(map.mouse.0), f64::from(map.mouse.1), w, h);
                let factor = if event.scroll[1] > 0.0 { 0.5 } else { 2.0 };
                map.blocks_per_pixel = (map.blocks_per_pixel * factor).clamp(WORLD_ZOOM.0, WORLD_ZOOM.1);
                let bpp = map.blocks_per_pixel;
                map.centre.0 = mx - (f64::from(map.mouse.0) - w / 2.0) * bpp;
                map.centre.1 = mz - (f64::from(map.mouse.1) - h / 2.0) * bpp;
            }
        }
        event.cancelled = true;
        Flow::Cancel
    }

    fn screen_mouse_button_pressed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonPressedPreEvent<'_>,
    ) -> Flow {
        if host.mod_screen() != Some(MOD_ID) {
            return Flow::Continue;
        }
        let mouse = (event.screen.mouse[0], event.screen.mouse[1]);
        if let Ok(mut st) = self.state.lock() {
            if st.menu.is_some() {
                let size = st.menu.as_ref().map_or((0.0, 0.0), |m| m.size);
                let action = st.menu.as_ref().and_then(|menu| {
                    menu_layout(&st, menu, size.0, size.1)
                        .into_iter()
                        .find(|(r, _, _, active)| *active && inside_rect(*r, mouse))
                        .map(|(_, _, a, _)| a)
                });
                if event.button == 0 {
                    if let Some(action) = action {
                        menu_action(host, &mut st, action);
                    }
                }
                event.cancelled = true;
                return Flow::Cancel;
            }
        }
        // Right click: removes the waypoint under the mouse, or puts one there.
        if event.button == 1 {
            if let Ok(mut st) = self.state.lock() {
                let target = st.world_map.as_ref().map(|map| {
                    let view = View { x: map.centre.0, z: map.centre.1, blocks_per_pixel: map.blocks_per_pixel, rotate: false, yaw: 0.0, round: false, outline: false, relief: true };
                    view.to_world(f64::from(event.screen.mouse[0]), f64::from(event.screen.mouse[1]), map.size.0 as f64, map.size.1 as f64)
                });
                // A waypoint within 6 pixels of the mouse is removed.
                let near = st.world_map.as_ref().and_then(|map| {
                    let view = View { x: map.centre.0, z: map.centre.1, blocks_per_pixel: map.blocks_per_pixel, rotate: false, yaw: 0.0, round: false, outline: false, relief: true };
                    let (w, h) = (map.size.0 as f64, map.size.1 as f64);
                    st.store
                        .visible_in(&st.dimension)
                        .map(|wp| {
                            let (px, py) = view.to_pixel(f64::from(wp.pos.x) + 0.5, f64::from(wp.pos.z) + 0.5, w, h);
                            (wp.id, (px - f64::from(mouse.0)).hypot(py - f64::from(mouse.1)))
                        })
                        .filter(|(_, d)| *d <= 6.0)
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                        .map(|(id, _)| id)
                });
                if let Some(removed) = near.and_then(|id| st.store.remove(id)) {
                    st.dirty = true;
                    st.notice(format!("- {}", removed.name));
                } else if let Some((wx, wz)) = target {
                    let (x, z) = (wx.floor() as i32, wz.floor() as i32);
                    let y = st.tiles.column(x, z).map_or(st.pos.y, |c| i32::from(c.1));
                    let n = st.store.all().iter().filter(|w| w.kind == WaypointKind::Normal).count() + 1;
                    let name = format!("Waypoint {n}");
                    let dimension = st.dimension.clone();
                    st.store.add(Waypoint {
                        id: 0,
                        initials: initials(&name),
                        name: name.clone(),
                        pos: BlockPos { x, y, z },
                        dimension,
                        color: PALETTE[n % PALETTE.len()],
                        visible: true,
                        kind: WaypointKind::Normal,
                        created: now_secs(),
                    });
                    st.dirty = true;
                    st.notice(format!("+ {name}"));
                }
            }
        }
        event.cancelled = true;
        Flow::Cancel
    }

    fn screen_key_pressed_pre(&self, host: &dyn ClientHost, event: &mut ScreenKeyPressedPreEvent<'_>) -> Flow {
        // Escape closes the screen as usual; Space centres the map on the player.
        if host.mod_screen() != Some(MOD_ID) || event.key.ends_with("escape") {
            return Flow::Continue;
        }
        if event.key.ends_with("space") {
            if let Ok(mut st) = self.state.lock() {
                let at = (st.exact[0], st.exact[2]);
                if let Some(map) = st.world_map.as_mut() {
                    map.centre = at;
                }
            }
        }
        event.cancelled = true;
        Flow::Cancel
    }
}
