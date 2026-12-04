//! Block Info: what the crosshair is on, in a small box at the top of the screen (Jade-like).
//!
//! * a block: its item icon, its name in the game's language, the mod it comes from, and the
//!   mining progress while you break it;
//! * a creature: its name, its spawn egg as icon when there is one, the mod, and its health.
//!
//! The target comes from the game's own pick (`crosshair_target`, the reach and occlusion of
//! vanilla). Names are looked up when the target changes, not every frame, and numbers are
//! written into a small buffer, so drawing allocates nothing each frame.
//!
//! Settings: `config/block_info-client.toml` (position, mod name, health, progress, box
//! opacity), reloaded when saved. Client-side only: it shows only what the client knows.

use std::fmt::Write as _;
use std::sync::Mutex;

use mod_api::{
    self, BlockBreakingState, BlockPos, BlockState, ClientHost, Config, ConfigKind, ConfigLoadingEvent,
    ConfigReloadingEvent, CrosshairTarget, EntityRef, GuiLayer, GuiLayerDrawEvent, GuiLayerPlacement, HostSide, Hooks,
    Identifier, ItemKey, LivingRef, RegisterConfigsEvent, RegisterGuiLayersEvent, RegistrationContext,
};

const MOD_ID: &str = "block_info";
const LAYER: &str = "block_info:box";

const PAD: f32 = 4.0;
const LINE: f32 = 10.0;
const ICON: f32 = 16.0;
const NAME_COLOUR: u32 = 0xFFFF_FFFF;
const MOD_COLOUR: u32 = 0xFF55_55FF;
const HEALTH_COLOUR: u32 = 0xFFFF_5555;
const PROGRESS_BACK: u32 = 0xFF40_4040;
const PROGRESS_FILL: u32 = 0xFFFF_FFFF;
const HEART: &str = "gui/sprites/hud/heart/full";

const DEFAULT_CONFIG: &str = "\
# Block Info (block_info). Saved changes apply in game within a second.

# Show the box: true or false.
enabled = true

# Where: top, top_left or top_right.
position = \"top\"

# Space from the top of the screen, in GUI pixels.
offset = 4

# Show the mod a block or creature comes from: true or false.
show_mod = true

# Show a creature's health: true or false.
show_health = true

# Show your mining progress on the block: true or false.
show_progress = true

# Box opacity, 0 (none) to 255.
background_alpha = 176
";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Position {
    Top,
    TopLeft,
    TopRight,
}

#[derive(Clone, Copy)]
struct Settings {
    enabled: bool,
    position: Position,
    offset: f32,
    show_mod: bool,
    show_health: bool,
    show_progress: bool,
    background_alpha: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            enabled: true,
            position: Position::Top,
            offset: 4.0,
            show_mod: true,
            show_health: true,
            show_progress: true,
            background_alpha: 176,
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
            "show_mod" => s.show_mod = flag(s.show_mod),
            "show_health" => s.show_health = flag(s.show_health),
            "show_progress" => s.show_progress = flag(s.show_progress),
            "offset" => s.offset = value.parse::<f32>().map_or(s.offset, |n| n.clamp(0.0, 200.0)),
            "background_alpha" => s.background_alpha = value.parse::<u32>().map_or(s.background_alpha, |n| n.min(255)),
            "position" => {
                s.position = match value {
                    "top_left" => Position::TopLeft,
                    "top_right" => Position::TopRight,
                    "top" => Position::Top,
                    _ => s.position,
                }
            }
            _ => {}
        }
    }
    s
}

/// What the crosshair is on, as far as the box cares.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Block(BlockPos, BlockState),
    Entity(EntityRef),
}

/// The text and icon of the current target, looked up once.
struct Shown {
    target: Target,
    name: String,
    mod_name: String,
    icon: Option<ItemKey>,
}

/// `minecraft` → `Minecraft`, `my_mod` → `My Mod`.
fn mod_display_name(namespace: &str) -> String {
    let mut out = String::with_capacity(namespace.len());
    for (i, word) in namespace.split(['_', '-']).filter(|w| !w.is_empty()).enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

/// A translation for `kind.namespace.path` (`block.minecraft.stone`), else the id's path.
fn translated(host: &dyn ClientHost, kind: &str, id: &str) -> (String, String) {
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
    let name = host.translate(&format!("{kind}.{namespace}.{path}")).unwrap_or_else(|| path.replace('_', " "));
    (name, mod_display_name(namespace))
}

fn look_up(host: &dyn ClientHost, target: Target) -> Shown {
    match target {
        Target::Block(_, state) => {
            let block = state.block();
            let (name, mod_name) = translated(host, "block", &block.id(host));
            Shown { target, name, mod_name, icon: host.block_item(block) }
        }
        Target::Entity(entity) => {
            let id = entity.kind(host).map(|k| k.id(host)).unwrap_or_default();
            let (mut name, mod_name) = translated(host, "entity", &id);
            // The game's own name: a name tag or a player's name, else the type's.
            if let Some(own) = entity.name(host).filter(|n| !n.is_empty()) {
                name = own;
            }
            let icon = Identifier::parse(&format!("{id}_spawn_egg")).ok().and_then(|egg| host.item_key(&egg));
            Shown { target, name, mod_name, icon }
        }
    }
}

/// A short line written into a fixed buffer, so it costs no allocation.
struct Line {
    buf: [u8; 32],
    len: usize,
}

impl Line {
    fn new() -> Self {
        Line { buf: [0; 32], len: 0 }
    }
    fn as_str(&self) -> &str {
        std::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

impl std::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let bytes = s.as_bytes();
        let end = self.len + bytes.len();
        if end > self.buf.len() {
            return Err(std::fmt::Error);
        }
        self.buf[self.len..end].copy_from_slice(bytes);
        self.len = end;
        Ok(())
    }
}

struct Mod {
    settings: Mutex<Settings>,
    shown: Mutex<Option<Shown>>,
}

impl Default for Mod {
    fn default() -> Self {
        Mod { settings: Mutex::new(Settings::default()), shown: Mutex::new(None) }
    }
}

impl Mod {
    fn load_settings(&self, mod_id: &str, text: &str) {
        if mod_id == MOD_ID {
            if let Ok(mut s) = self.settings.lock() {
                *s = parse_settings(text);
            }
        }
    }
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register_configs(&self, _host: HostSide, event: &mut RegisterConfigsEvent<'_>) {
        event.configs.push(Config::new(MOD_ID, ConfigKind::Client, DEFAULT_CONFIG));
    }

    fn config_loading(&self, _host: HostSide, event: &mut ConfigLoadingEvent<'_>) {
        self.load_settings(&event.config.mod_id, &event.config.text);
    }

    fn config_reloading(&self, _host: HostSide, event: &mut ConfigReloadingEvent<'_>) {
        self.load_settings(&event.config.mod_id, &event.config.text);
    }

    fn register_gui_layers(&self, _context: &RegistrationContext, event: &mut RegisterGuiLayersEvent<'_>) {
        // Under the boss bars and the tab list, over the crosshair.
        event.layers.push(GuiLayer {
            id: LAYER.to_owned(),
            placement: GuiLayerPlacement::Below("minecraft:boss_overlay".to_owned()),
        });
    }

    fn gui_layer_draw(&self, host: &dyn ClientHost, event: &mut GuiLayerDrawEvent<'_>) {
        if event.layer != LAYER {
            return;
        }
        let Some(settings) = self.settings.lock().ok().map(|s| *s) else { return };
        if !settings.enabled {
            return;
        }
        let target = match host.crosshair_target() {
            Some(CrosshairTarget::Block { pos, state, .. }) => Target::Block(pos, state),
            Some(CrosshairTarget::Entity { entity, .. }) => Target::Entity(entity),
            _ => return,
        };
        let Ok(mut shown) = self.shown.lock() else { return };
        if shown.as_ref().is_none_or(|s| s.target != target) {
            *shown = Some(look_up(host, target));
        }
        let Some(shown) = shown.as_ref() else { return };

        // Optional lines, written without allocating.
        let mut health = Line::new();
        if let (true, Target::Entity(entity)) = (settings.show_health, target) {
            let living = LivingRef::new(entity);
            if let (Some(hp), Some(max)) = (living.health(host), living.max_health(host)) {
                let _ = write!(health, "{:.1} / {:.0}", hp.max(0.0), max);
            }
        }
        let progress = match (settings.show_progress, target) {
            (true, Target::Block(pos, _)) => host.local_player().and_then(|p| p.block_breaking(host)).and_then(|b| match b {
                BlockBreakingState::Breaking { position, progress, .. } if position == pos => Some(progress.clamp(0.0, 1.0)),
                _ => None,
            }),
            _ => None,
        };

        let draw = &mut *event.draw;
        let [w, _h] = draw.size();
        let icon_w = if shown.icon.is_some() { ICON + PAD } else { 0.0 };
        let heart_w = if health.len > 0 { 10.0 } else { 0.0 };
        let mut text_w = draw.text_width(&shown.name);
        let mut lines = 1.0;
        if settings.show_mod {
            text_w = text_w.max(draw.text_width(&shown.mod_name));
            lines += 1.0;
        }
        if health.len > 0 {
            text_w = text_w.max(heart_w + draw.text_width(health.as_str()));
            lines += 1.0;
        }
        let box_w = (PAD + icon_w + text_w + PAD).max(60.0);
        let bar_h = if progress.is_some() { 4.0 } else { 0.0 };
        let box_h = (PAD + lines * LINE + bar_h + PAD - 2.0).max(ICON + 2.0 * PAD);
        let x = match settings.position {
            Position::Top => ((w - box_w) / 2.0).round(),
            Position::TopLeft => 4.0,
            Position::TopRight => w - box_w - 4.0,
        };
        let y = settings.offset;
        draw.fill([x, y, box_w, box_h], settings.background_alpha << 24 | 0x0010_0010);
        if let Some(icon) = shown.icon {
            draw.item(icon, [x + PAD, y + (box_h - ICON) / 2.0], ICON);
        }
        let tx = x + PAD + icon_w;
        let mut ty = y + PAD;
        draw.text(&shown.name, [tx, ty], NAME_COLOUR, true);
        ty += LINE;
        if settings.show_mod {
            draw.text(&shown.mod_name, [tx, ty], MOD_COLOUR, true);
            ty += LINE;
        }
        if health.len > 0 {
            draw.sprite(HEART, [0.0, 0.0, 9.0, 9.0], [tx, ty - 1.0, 9.0, 9.0], None);
            draw.text(health.as_str(), [tx + heart_w, ty], HEALTH_COLOUR, true);
        }
        if let Some(p) = progress {
            let bar = [x + PAD, y + box_h - PAD - 2.0, box_w - 2.0 * PAD, 2.0];
            draw.fill(bar, PROGRESS_BACK);
            draw.fill([bar[0], bar[1], bar[2] * p, bar[3]], PROGRESS_FILL);
        }
    }
}
