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
//! * World map (the map key, Y): a full screen of the explored world. Drag to move, scroll to
//!   zoom, right-click to put a waypoint there, Escape to close.
//! * Waypoints: initials in their colour, pinned to the rim when out of range; a key adds one
//!   where the player stands, another removes the nearest. A death point each time the player
//!   dies; temporary points vanish when reached. Kept in `config/minimap_plus/<world>.toml`.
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
    ScreenMouseScrolledPreEvent, ScreenRenderPostEvent,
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
/// Explored tiles are written at most this often, in seconds.
const SAVE_EVERY: u64 = 30;
/// World map zoom limits, blocks per pixel.
const WORLD_ZOOM: (f64, f64) = (0.25, 16.0);

const KEYS: [(&str, &str); 5] = [
    ("world_map", "key.keyboard.y"),
    ("zoom", "key.keyboard.c"),
    ("add_waypoint", "key.keyboard.k"),
    ("remove_waypoint", "key.keyboard.n"),
    ("toggle", "key.keyboard.unknown"),
];

const DEFAULT_CONFIG: &str = "\
# Minimap Plus (minimap_plus). Saved changes apply in game within a second.
# Keys are in Options > Controls: Y world map, C zoom, K add a waypoint, N remove the nearest.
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

# Show the coordinates under the map: true or false.
coordinates = true

# How many death points to keep (0: none).
death_points = 3
";

#[derive(Clone, Copy)]
struct Settings {
    enabled: bool,
    corner: Corner,
    size: f32,
    zoom: usize,
    rotate: bool,
    round: bool,
    coordinates: bool,
    death_points: usize,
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
            coordinates: true,
            death_points: 3,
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
                tick: 0,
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
                    let centre = (st.exact[0], st.exact[2]);
                    st.world_map =
                        Some(WorldMap { centre, blocks_per_pixel: 1.0, size: (0, 0), mouse: (0.0, 0.0) });
                }
            }
        }
        let open = host.mod_screen() == Some(MOD_ID);
        let upload = {
            let host_ro: &dyn ClientHost = &*host;
            let Ok(mut st) = self.state.lock() else { return };
            st.tick += 1;
            if !open && st.world_map.take().is_some() {
                st.image = Image::Nothing;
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
        if !s.round {
            draw.fill([x - 1.0, y - 1.0, s.size + 2.0, s.size + 2.0], 0xC000_0000);
        }
        // The picture, shifted by what the player moved since it was drawn.
        let span = st.minimap_span();
        let scale = span / px;
        let pad = (span - s.size) / 2.0;
        let (ox, oy) = view.to_pixel(st.exact[0], st.exact[2], f64::from(px), f64::from(px));
        let shift = ((ox as f32 - px / 2.0) * scale, (oy as f32 - px / 2.0) * scale);
        let _ = draw.push_clip([x, y, s.size, s.size]);
        draw.sprite(MOD_IMAGE, [0.0, 0.0, px, px], [x - pad - shift.0, y - pad - shift.1, span, span], None);
        let centre = (x + s.size / 2.0, y + s.size / 2.0);
        let radius = f64::from(s.size / 2.0 - 3.0);
        let shape = if s.round { Shape::Circle } else { Shape::Square };
        let pixels_per_block = f64::from(scale) / view.blocks_per_pixel;
        draw_waypoints(draw, &st, false, |wx, wz| {
            let (mx, my) = world_to_map(wx - st.exact[0], wz - st.exact[2], st.yaw, s.rotate, pixels_per_block);
            let (mx, my, rim) = clamp_to_shape(mx, my, radius, shape);
            (centre.0 + mx as f32, centre.1 + my as f32, rim)
        });
        let _ = draw.pop_clip();
        // The player's arrow, and the cardinal letters on a north-up map.
        let arrow = if s.rotate { 0.0 } else { st.yaw + 180.0 };
        draw_arrow(draw, centre.0, centre.1, arrow, (s.size / 64.0).clamp(0.6, 1.5));
        if s.rotate {
            let (sn, cs) = f64::from(st.yaw).to_radians().sin_cos();
            let reach = s.size / 2.0 - 5.0;
            let (nx, ny) = (-sn as f32, -cs as f32);
            let tw = draw.text_width("N");
            draw.text("N", [centre.0 + nx * reach - tw / 2.0, centre.1 + ny * reach - 4.0], 0xFFFF_5555, true);
        } else {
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

        // Coordinates and the last notice, under the map (above it in a bottom corner).
        let mut coords = Buf::new();
        if s.coordinates {
            let _ = write!(coords, "{}, {}, {}", st.pos.x, st.pos.y, st.pos.z);
        }
        let notice = st.notice.as_ref().filter(|(_, at)| at.elapsed().as_secs() < NOTICE_SECONDS).map(|(t, _)| t.as_str());
        for line in [Some(coords.as_str()).filter(|t| !t.is_empty()), notice].into_iter().flatten() {
            let tw = draw.text_width(line);
            let bw = s.size.max(tw + 4.0);
            let (bx, by) = event.corners.place(s.corner, bw, 11.0);
            draw.fill([bx, by, bw, 11.0], 0x9000_0000);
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
        let current = View { x: centre.0, z: centre.1, blocks_per_pixel: bpp, rotate: false, yaw: 0.0, round: false, outline: false };
        let (fw, fh) = (f64::from(w), f64::from(h));
        draw_waypoints(draw, &st, true, |wx, wz| {
            let (px, py) = current.to_pixel(wx, wz, fw, fh);
            (px as f32, py as f32, false)
        });
        let (ppx, ppy) = current.to_pixel(st.exact[0], st.exact[2], fw, fh);
        draw_arrow(draw, ppx as f32, ppy as f32, st.yaw + 180.0, 1.2);
        // Title, the position under the mouse, and the controls.
        let (mx, mz) = current.to_world(f64::from(mouse.0), f64::from(mouse.1), fw, fh);
        let mut line = Buf::new();
        let _ = write!(line, "X {}  Z {}", mx.floor() as i64, mz.floor() as i64);
        draw.fill([0.0, 0.0, w, 12.0], 0xA000_0000);
        draw.text("World map", [4.0, 2.0], 0xFFFF_FFFF, true);
        let lw = draw.text_width(line.as_str());
        draw.text(line.as_str(), [w - lw - 4.0, 2.0], 0xFFFF_FF55, true);
        let help = "Drag: move   Scroll: zoom   Right click: waypoint   Esc: close";
        let hw = draw.text_width(help);
        draw.fill([0.0, h - 12.0, w, 12.0], 0xA000_0000);
        draw.text(help, [(w - hw) / 2.0, h - 10.0], 0xFFAA_AAAA, true);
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
            if let Some(map) = st.world_map.as_mut() {
                // Zoom around the mouse: the block under it stays under it.
                let (w, h) = (map.size.0 as f64, map.size.1 as f64);
                let before = View { x: map.centre.0, z: map.centre.1, blocks_per_pixel: map.blocks_per_pixel, rotate: false, yaw: 0.0, round: false, outline: false };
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
        // Right click: a waypoint at the block under the mouse.
        if event.button == 1 {
            if let Ok(mut st) = self.state.lock() {
                let target = st.world_map.as_ref().map(|map| {
                    let view = View { x: map.centre.0, z: map.centre.1, blocks_per_pixel: map.blocks_per_pixel, rotate: false, yaw: 0.0, round: false, outline: false };
                    view.to_world(f64::from(event.screen.mouse[0]), f64::from(event.screen.mouse[1]), map.size.0 as f64, map.size.1 as f64)
                });
                if let Some((wx, wz)) = target {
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
        // Escape closes the screen as usual; other keys do nothing on the map.
        if host.mod_screen() != Some(MOD_ID) || event.key.ends_with("escape") {
            return Flow::Continue;
        }
        event.cancelled = true;
        Flow::Cancel
    }
}
