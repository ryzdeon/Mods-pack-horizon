//! Inventory HUD: armour and held items with their durability, beside the hotbar
//! (InventoryHUD+-like).
//!
//! One row per worn armour piece and per held item that wears out: its icon and what is
//! left of its durability, green, then yellow under half, red under a quarter. Holding a bow
//! or a crossbow adds a row with the arrows in the inventory.
//!
//! The items are read once per tick (20 times a second), not every frame, and the rows reuse
//! their buffers, so drawing allocates nothing.
//!
//! Settings: `config/inventory_hud-client.toml` (position, durability as a number or a
//! percentage, hide items that do not wear out), reloaded when saved. Client-side only.

use std::fmt::Write as _;
use std::sync::Mutex;

use mod_api::{
    self, ClientHost, ClientTickPostEvent, Config, ConfigKind, ConfigLoadingEvent, ConfigReloadingEvent,
    EquipmentSlot, GuiLayer, GuiLayerDrawEvent, GuiLayerPlacement, HostSide, Hooks, Identifier, ItemKey, ItemStack,
    LivingRef, RegisterConfigsEvent, RegisterGuiLayersEvent, RegistrationContext, Tag,
};

const MOD_ID: &str = "inventory_hud";
const LAYER: &str = "inventory_hud:items";
const MAX_DAMAGE: &str = "minecraft:max_damage";
const ROW: f32 = 17.0;
const ICON: f32 = 16.0;
const ARMOUR: [EquipmentSlot; 4] = [EquipmentSlot::Head, EquipmentSlot::Chest, EquipmentSlot::Legs, EquipmentSlot::Feet];

const DEFAULT_CONFIG: &str = "\
# Inventory HUD (inventory_hud). Saved changes apply in game within a second.

# Where: hotbar_left (beside the hotbar), top_left, top_right, bottom_left or bottom_right.
position = \"hotbar_left\"

# Durability as \"number\" (left uses) or \"percent\".
durability = \"number\"

# Show held items that do not wear out (blocks, food…): true or false.
show_all_held = false

# Show the arrows in the inventory when holding a bow or crossbow: true or false.
show_arrows = true
";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Position {
    HotbarLeft,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Clone, Copy)]
struct Settings {
    position: Position,
    percent: bool,
    show_all_held: bool,
    show_arrows: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { position: Position::HotbarLeft, percent: false, show_all_held: false, show_arrows: true }
    }
}

fn parse_settings(text: &str) -> Settings {
    let mut s = Settings::default();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim().trim_matches('"').trim();
        match key.trim() {
            "position" => {
                s.position = match value {
                    "hotbar_left" => Position::HotbarLeft,
                    "top_left" => Position::TopLeft,
                    "top_right" => Position::TopRight,
                    "bottom_left" => Position::BottomLeft,
                    "bottom_right" => Position::BottomRight,
                    _ => s.position,
                }
            }
            "durability" => s.percent = value == "percent",
            "show_all_held" => s.show_all_held = value == "true",
            "show_arrows" => s.show_arrows = value != "false",
            _ => {}
        }
    }
    s
}

/// One row: an item and its text.
struct Row {
    stack: Option<ItemStack>,
    text: [u8; 16],
    len: usize,
    colour: u32,
}

impl Row {
    fn text(&self) -> &str {
        std::str::from_utf8(&self.text[..self.len]).unwrap_or("")
    }
}

impl std::fmt::Write for Row {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let end = self.len + s.len();
        if end > self.text.len() {
            return Err(std::fmt::Error);
        }
        self.text[self.len..end].copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// Item keys looked up once.
struct Keys {
    bow: Option<ItemKey>,
    crossbow: Option<ItemKey>,
    arrows: [Option<ItemKey>; 3],
}

fn key(host: &dyn ClientHost, id: &str) -> Option<ItemKey> {
    Identifier::parse(id).ok().and_then(|id| host.item_key(&id))
}

impl Keys {
    fn new(host: &dyn ClientHost) -> Self {
        Keys {
            bow: key(host, "minecraft:bow"),
            crossbow: key(host, "minecraft:crossbow"),
            arrows: [
                key(host, "minecraft:arrow"),
                key(host, "minecraft:spectral_arrow"),
                key(host, "minecraft:tipped_arrow"),
            ],
        }
    }
}

fn int(tag: &Tag) -> Option<u32> {
    match tag {
        Tag::Int(n) => u32::try_from(*n).ok(),
        Tag::Short(n) => u32::try_from(*n).ok(),
        Tag::Byte(n) => u32::try_from(*n).ok(),
        _ => None,
    }
}

/// The stack's maximum durability: its own component, else the item's default. None for an
/// item that does not wear out.
fn max_damage(host: &dyn ClientHost, stack: &ItemStack) -> Option<u32> {
    if let Some(components) = stack.components() {
        if let Some((_, v)) = components.as_nbt().iter().find(|(k, _)| k.to_string_lossy() == MAX_DAMAGE) {
            return int(v).filter(|&n| n > 0);
        }
    }
    host.item_default_component(stack.item(), MAX_DAMAGE).as_ref().and_then(int).filter(|&n| n > 0)
}

fn durability_colour(left: u32, max: u32) -> u32 {
    let f = left as f32 / max.max(1) as f32;
    if f > 0.5 {
        0xFF55_FF55
    } else if f > 0.25 {
        0xFFFF_FF55
    } else {
        0xFFFF_5555
    }
}

struct State {
    keys: Option<Keys>,
    rows: Vec<Row>,
    used: usize,
    /// Vanilla draws the off-hand slot left of the hotbar when it holds something.
    off_hand: bool,
}

impl State {
    /// The next row, reusing its buffer.
    fn next_row(&mut self) -> &mut Row {
        if self.used == self.rows.len() {
            self.rows.push(Row { stack: None, text: [0; 16], len: 0, colour: 0xFFFF_FFFF });
        }
        let row = &mut self.rows[self.used];
        self.used += 1;
        row.len = 0;
        row.colour = 0xFFFF_FFFF;
        row
    }
}

struct Mod {
    settings: Mutex<Settings>,
    state: Mutex<State>,
}

impl Default for Mod {
    fn default() -> Self {
        Mod {
            settings: Mutex::new(Settings::default()),
            state: Mutex::new(State { keys: None, rows: Vec::new(), used: 0, off_hand: false }),
        }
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

    /// Reads the items into the rows.
    fn refresh(&self, host: &dyn ClientHost, settings: Settings) {
        let Ok(mut state) = self.state.lock() else { return };
        state.used = 0;
        let Some(player) = host.local_player() else { return };
        if state.keys.is_none() {
            state.keys = Some(Keys::new(host));
        }
        let living = LivingRef::new(player.entity());
        state.off_hand = living.equipment(host, EquipmentSlot::OffHand).is_some_and(|s| s.count() > 0);
        let mut holds_bow = false;
        let slots = ARMOUR.iter().map(|s| (*s, true)).chain([(EquipmentSlot::MainHand, false), (EquipmentSlot::OffHand, false)]);
        for (slot, armour) in slots {
            let Some(stack) = living.equipment(host, slot).filter(|s| s.count() > 0) else { continue };
            if let Some(keys) = state.keys.as_ref() {
                let item = Some(stack.item());
                holds_bow |= !armour && (item == keys.bow || item == keys.crossbow);
            }
            let max = max_damage(host, &stack);
            if max.is_none() && (armour || !settings.show_all_held) {
                continue;
            }
            let row = state.next_row();
            match max {
                Some(max) => {
                    let left = max.saturating_sub(stack.damage());
                    row.colour = durability_colour(left, max);
                    let _ = if settings.percent {
                        write!(row, "{}%", u64::from(left) * 100 / u64::from(max))
                    } else {
                        write!(row, "{left}")
                    };
                }
                None if stack.count() > 1 => {
                    let _ = write!(row, "{}", stack.count());
                }
                None => {}
            }
            row.stack = Some(stack);
        }
        if holds_bow && settings.show_arrows {
            let arrows = state.keys.as_ref().map(|k| k.arrows).unwrap_or_default();
            let mut total = 0u32;
            let mut shown: Option<ItemStack> = None;
            for stack in player.inventory(host).unwrap_or_default() {
                if arrows.contains(&Some(stack.item())) {
                    total = total.saturating_add(stack.count());
                    if shown.is_none() {
                        shown = Some(stack);
                    }
                }
            }
            if let Some(arrow) = shown {
                let row = state.next_row();
                let _ = write!(row, "{total}");
                row.stack = Some(arrow);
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

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        let settings = self.settings.lock().map(|s| *s).unwrap_or_default();
        self.refresh(&*host, settings);
    }

    fn register_gui_layers(&self, _context: &RegistrationContext, event: &mut RegisterGuiLayersEvent<'_>) {
        event.layers.push(GuiLayer {
            id: LAYER.to_owned(),
            placement: GuiLayerPlacement::Above("minecraft:hotbar".to_owned()),
        });
    }

    fn gui_layer_draw(&self, _host: &dyn ClientHost, event: &mut GuiLayerDrawEvent<'_>) {
        if event.layer != LAYER {
            return;
        }
        let settings = self.settings.lock().map(|s| *s).unwrap_or_default();
        let Ok(state) = self.state.lock() else { return };
        let rows = &state.rows[..state.used];
        if rows.is_empty() {
            return;
        }
        let draw = &mut *event.draw;
        let [w, h] = draw.size();
        let text_w = rows.iter().map(|r| draw.text_width(r.text())).fold(0.0, f32::max);
        let block_w = ICON + 2.0 + text_w;
        let block_h = rows.len() as f32 * ROW;
        let (x, y) = match settings.position {
            // Left of the hotbar (182 wide, centred), bottom-aligned with it, and left of
            // vanilla's off-hand slot (29 wide) when that slot shows.
            Position::HotbarLeft => {
                let off_hand = if state.off_hand { 29.0 } else { 0.0 };
                (w / 2.0 - 91.0 - off_hand - 6.0 - block_w, h - block_h - 2.0)
            }
            Position::TopLeft => (2.0, 2.0),
            Position::TopRight => (w - block_w - 2.0, 2.0),
            Position::BottomLeft => (2.0, h - block_h - 2.0),
            Position::BottomRight => (w - block_w - 2.0, h - block_h - 2.0),
        };
        for (i, row) in rows.iter().enumerate() {
            let ry = y + i as f32 * ROW;
            if let Some(stack) = &row.stack {
                draw.gui_draw_item_with(stack, [x, ry], Some(""));
            }
            draw.text(row.text(), [x + ICON + 2.0, ry + 4.0], row.colour, true);
        }
    }
}
