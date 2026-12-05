//! Minimap Plus: Horizon's minimap, with what Xaero's Minimap adds around it.
//!
//! * The map itself is Horizon's (the `minimap` hook): terrain, the player's arrow, north.
//!   This mod chooses its corner, size, zoom, shape and whether it turns with the player.
//! * Waypoints on the map: initials in their colour, pinned to the rim when out of range;
//!   one key adds a waypoint where the player stands, another removes the nearest one.
//! * A death point each time the player dies (the last few are kept).
//! * Temporary waypoints disappear when reached.
//! * The coordinates under the map.
//!
//! Waypoints are kept per world and per server, in `config/minimap_plus/<world>.toml`
//! (editable by hand: names, colours, hide with `visible = false`). Settings in
//! `config/minimap_plus-client.toml`. Keys in Controls. Client-side only.

use std::fmt::Write as _;
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use hp_waypoints::geometry::{clamp_to_shape, step_zoom, world_to_map, Shape, ZOOM_LEVELS};
use hp_waypoints::store::initials;
use hp_waypoints::{BlockPos, Waypoint, WaypointKind, WaypointStore, WorldKey, PALETTE};
use mod_api::{
    self, ClientHost, ClientTickPostEvent, Config, ConfigKind, ConfigLoadingEvent, ConfigPath, ConfigReloadingEvent,
    Corner, EffectCategory, HostSide, Hooks, KeyConflictContext, KeyRegistration, LivingRef, Minimap, MinimapEvent,
    RegisterConfigsEvent, Registrar, RegistrationContext, RenderGuiPostEvent,
};

const MOD_ID: &str = "minimap_plus";
/// Horizon's corner margin (`extras_hud::MARGIN`) and its map image's side in pixels.
const MARGIN: f32 = 2.0;
const IMAGE: f32 = 128.0;
const NOTICE_SECONDS: u64 = 3;
/// How close the nearest waypoint must be to be removed by the key, in blocks.
const REMOVE_RADIUS: f64 = 8.0;

const KEYS: [(&str, &str); 5] = [
    ("toggle", "key.keyboard.y"),
    ("zoom_in", "key.keyboard.equal"),
    ("zoom_out", "key.keyboard.minus"),
    ("add_waypoint", "key.keyboard.b"),
    ("remove_waypoint", "key.keyboard.n"),
];

const DEFAULT_CONFIG: &str = "\
# Minimap Plus (minimap_plus). Saved changes apply in game within a second.
# Keys are in Options > Controls. Waypoints are in config/minimap_plus/<world>.toml.

# Show the minimap: true or false (the toggle key switches it too).
enabled = true

# Corner: top_left, top_right, bottom_left or bottom_right. The top left keeps clear of
# server scoreboards (on the right); Horizon's FPS and ping move below the map.
corner = \"top_left\"

# Side length in GUI pixels (16 to 256).
size = 64

# Zoom level at start: 0 (closest) to 5.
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

struct MapState {
    /// The settings file's values; `zoom` and `shown` are what the keys changed since.
    settings: Settings,
    zoom: usize,
    shown: bool,
    /// The world or server the waypoints belong to, and their file.
    world: Option<WorldKey>,
    file: Option<ConfigPath>,
    store: WaypointStore,
    dirty: bool,
    /// The player's last block position, dimension and look, read each tick.
    pos: BlockPos,
    exact: [f64; 3],
    yaw: f32,
    dimension: String,
    alive: bool,
    /// Height the status effect icons take at the top right (Horizon keeps it free).
    effect_rows: f32,
    notice: Option<(String, Instant)>,
}

impl MapState {
    fn notice(&mut self, text: String) {
        self.notice = Some((text, Instant::now()));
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

fn load(host: &dyn ClientHost, file: &ConfigPath) -> WaypointStore {
    host.config_files()
        .read(file)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| WaypointStore::from_toml(&text).ok())
        .unwrap_or_default()
}

fn save(host: &dyn ClientHost, file: &ConfigPath, store: &WaypointStore) {
    let _ = host.config_files().write(file, store.to_toml().as_bytes());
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
                pos: BlockPos::default(),
                exact: [0.0; 3],
                yaw: 0.0,
                dimension: String::new(),
                alive: true,
                effect_rows: 0.0,
                notice: None,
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
        }
    }
}

/// A short line written into a fixed buffer, so drawing allocates nothing.
struct Buf {
    bytes: [u8; 40],
    len: usize,
}

impl Buf {
    fn new() -> Self {
        Buf { bytes: [0; 40], len: 0 }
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

/// Top-left corner of Horizon's map in the GUI, as `extras_hud::draw_minimap` places it: first
/// in its corner, below the effect icons' rows at the top right.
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

    fn minimap(&self, _host: &dyn ClientHost, _event: &mut MinimapEvent) -> Option<Minimap> {
        let st = self.state.lock().ok()?;
        if !st.shown {
            return None;
        }
        let s = st.settings;
        Some(Minimap {
            corner: s.corner,
            size: s.size,
            blocks_per_pixel: ZOOM_LEVELS[st.zoom.min(ZOOM_LEVELS.len() - 1)] as f32,
            rotate: s.rotate,
            round: s.round,
        })
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        let clicks = KEYS.map(|(id, _)| {
            let mut n = 0;
            while host.consume_click(MOD_ID, id) {
                n += 1;
            }
            n
        });
        let host: &dyn ClientHost = &*host;
        let Ok(mut st) = self.state.lock() else { return };

        // The world's waypoints, loaded when the world changes.
        let world = world_key(host);
        if world != st.world {
            if let (true, Some(file)) = (st.dirty, st.file.as_ref()) {
                save(host, file, &st.store);
            }
            st.file = world.as_ref().and_then(|w| ConfigPath::new(&format!("{MOD_ID}/{}.toml", w.folder_name())).ok());
            st.store = st.file.as_ref().map(|f| load(host, f)).unwrap_or_default();
            st.world = world;
            st.dirty = false;
        }

        let Some(player) = host.local_player() else { return };
        let entity = player.entity();
        let living = LivingRef::new(entity);
        if let Some(p) = entity.position(host) {
            st.exact = p;
            st.pos = BlockPos { x: p[0].floor() as i32, y: p[1].floor() as i32, z: p[2].floor() as i32 };
        }
        st.yaw = entity.rotation(host).map_or(st.yaw, |r| r[0]);
        if let Some(dim) = player.dimension(host) {
            if dim.to_string() != st.dimension {
                st.dimension = dim.to_string();
            }
        }
        // Rows Horizon keeps free for the effect icons (25, or 50 with a harmful one).
        let effects = living.effects(host).unwrap_or_default();
        st.effect_rows = if effects.is_empty() || !host.playing() {
            0.0
        } else if effects.iter().any(|e| e.id.category(host) != Some(EffectCategory::Beneficial)) {
            50.0
        } else {
            25.0
        };

        // Keys.
        if clicks[0] % 2 == 1 {
            st.shown = !st.shown;
        }
        let zoom_step = clicks[2] as i32 - clicks[1] as i32;
        if zoom_step != 0 {
            st.zoom = step_zoom(st.zoom, zoom_step);
        }
        let (pos, dimension) = (st.pos, st.dimension.clone());
        for _ in 0..clicks[3] {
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
        for _ in 0..clicks[4] {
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
        let alive = living.health(host).is_none_or(|hp| hp > 0.0);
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
            if let Some(file) = st.file.as_ref() {
                save(host, file, &st.store);
            }
            st.dirty = false;
        }
    }

    fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        let Ok(st) = self.state.lock() else { return };
        if !st.shown || !host.native_corner_shown(st.settings.corner) {
            return;
        }
        let s = st.settings;
        let draw = &mut *event.draw;
        let screen = draw.size();
        let (x, y) = map_origin(s.corner, s.size, screen, st.effect_rows);
        let centre = (x + s.size / 2.0, y + s.size / 2.0);
        let bpp = ZOOM_LEVELS[st.zoom.min(ZOOM_LEVELS.len() - 1)];
        // GUI pixels per block, and the rim inside the map's border.
        let scale = f64::from(s.size / IMAGE) / bpp;
        let radius = f64::from(s.size / 2.0 - 3.0);
        let shape = if s.round { Shape::Circle } else { Shape::Square };

        for w in st.store.visible_in(&st.dimension) {
            let dx = f64::from(w.pos.x) + 0.5 - st.exact[0];
            let dz = f64::from(w.pos.z) + 0.5 - st.exact[2];
            let (mx, my) = world_to_map(dx, dz, st.yaw, s.rotate, scale);
            let (mx, my, on_rim) = clamp_to_shape(mx, my, radius, shape);
            let (px, py) = (centre.0 + mx as f32, centre.1 + my as f32);
            let colour = 0xFF00_0000 | (w.color & 0x00FF_FFFF);
            let size = if on_rim { 3.0 } else { 5.0 };
            draw.fill([px - size / 2.0 - 1.0, py - size / 2.0 - 1.0, size + 2.0, size + 2.0], 0xFF00_0000);
            draw.fill([px - size / 2.0, py - size / 2.0, size, size], colour);
            if !on_rim {
                let tw = draw.text_width(&w.initials);
                draw.text(&w.initials, [px - tw / 2.0, py - 11.0], colour, true);
            }
        }

        // Coordinates and the last notice, under the map (above it in a bottom corner).
        let mut lines: [Option<&str>; 2] = [None, None];
        let mut coords = Buf::new();
        if s.coordinates {
            let _ = write!(coords, "{}, {}, {}", st.pos.x, st.pos.y, st.pos.z);
            lines[0] = Some(coords.as_str());
        }
        if let Some((text, at)) = &st.notice {
            if at.elapsed().as_secs() < NOTICE_SECONDS {
                lines[1] = Some(text);
            }
        }
        for line in lines.into_iter().flatten() {
            let tw = draw.text_width(line);
            let (bx, by) = event.corners.place(s.corner, s.size.max(tw + 4.0), 11.0);
            let tx = bx + (s.size.max(tw + 4.0) - tw) / 2.0;
            draw.fill([bx, by, s.size.max(tw + 4.0), 11.0], 0x9000_0000);
            draw.text(line, [tx, by + 2.0], 0xFFFF_FFFF, true);
        }
    }
}
