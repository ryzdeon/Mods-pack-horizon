//! Inventory HUD: armour and held items with their durability, beside the hotbar
//! (InventoryHUD+-like).
//!
//! Each slot has its own fixed row, empty or not: head, chest, legs, feet, main hand, off
//! hand; by default the head, chest and main hand left of the hotbar and the legs, feet and
//! off hand right of it. A row shows the item's icon and what is left of its durability, green, then yellow
//! under half, red under a quarter. Holding a bow or a crossbow adds a row with the arrows in
//! the inventory, on the far side, so the other rows never move. The icons stay in one
//! column whatever the numbers' width.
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
/// The slots, one fixed row each, from the top.
const SLOTS: [EquipmentSlot; 6] = [
    EquipmentSlot::Head,
    EquipmentSlot::Chest,
    EquipmentSlot::Legs,
    EquipmentSlot::Feet,
    EquipmentSlot::MainHand,
    EquipmentSlot::OffHand,
];
/// The arrows' row, after the slots'.
const ARROWS: usize = SLOTS.len();

const DEFAULT_CONFIG: &str = "\
# Inventory HUD (inventory_hud). Saved changes apply in game within a second.

# Where: hotbar_sides (head, chest and main hand left of the hotbar; legs, feet and off
# hand right of it), hotbar_left (one column left of the hotbar), top_left, top_right,
# bottom_left or bottom_right.
position = \"hotbar_sides\"

# Durability as \"number\" (left uses) or \"percent\".
durability = \"number\"

# Show held items that do not wear out (blocks, food…): true or false.
show_all_held = false

# Show the arrows in the inventory when holding a bow or crossbow: true or false.
show_arrows = true
";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Position {
    HotbarSides,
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
        Settings { position: Position::HotbarSides, percent: false, show_all_held: false, show_arrows: true }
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
                    "hotbar_sides" => Position::HotbarSides,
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
    /// One row per slot, then the arrows' row.
    rows: [Row; SLOTS.len() + 1],
    /// Anything to show at all.
    any: bool,
}

impl State {
    fn clear(&mut self) {
        for row in &mut self.rows {
            row.stack = None;
            row.len = 0;
            row.colour = 0xFFFF_FFFF;
        }
        self.any = false;
    }
}

fn empty_row() -> Row {
    Row { stack: None, text: [0; 16], len: 0, colour: 0xFFFF_FFFF }
}

struct Mod {
    settings: Mutex<Settings>,
    state: Mutex<State>,
}

impl Default for Mod {
    fn default() -> Self {
        Mod {
            settings: Mutex::new(Settings::default()),
            state: Mutex::new(State { keys: None, rows: std::array::from_fn(|_| empty_row()), any: false }),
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
        state.clear();
        let Some(player) = host.local_player() else { return };
        if state.keys.is_none() {
            state.keys = Some(Keys::new(host));
        }
        let living = LivingRef::new(player.entity());
        let mut holds_bow = false;
        for (i, slot) in SLOTS.iter().enumerate() {
            let Some(stack) = living.equipment(host, *slot).filter(|s| s.count() > 0) else { continue };
            let held = i >= 4;
            if let Some(keys) = state.keys.as_ref() {
                let item = Some(stack.item());
                holds_bow |= held && (item == keys.bow || item == keys.crossbow);
            }
            let max = max_damage(host, &stack);
            // Held items that do not wear out: shown only when asked (the row stays either way).
            if max.is_none() && held && !settings.show_all_held {
                continue;
            }
            let row = &mut state.rows[i];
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
            state.any = true;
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
                let row = &mut state.rows[ARROWS];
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
        if !state.any {
            return;
        }
        let draw = &mut *event.draw;
        let [w, h] = draw.size();
        // Where each row goes: its icon's x, its y, and whether its number is left of the icon.
        let place = |i: usize| -> (f32, f32, bool) {
            match settings.position {
                // Head, chest, main hand left of the hotbar (and of vanilla's off-hand slot, 29
                // wide); legs, feet, off hand right of it; bottom-aligned with the hotbar; the
                // numbers outward. The arrows go above the left column.
                Position::HotbarSides => {
                    let rows = 3.0;
                    let top = h - rows * ROW - 2.0;
                    let left_x = w / 2.0 - 91.0 - 29.0 - 4.0 - ICON;
                    let right_x = w / 2.0 + 91.0 + 4.0;
                    match i {
                        0 | 1 => (left_x, top + i as f32 * ROW, true),
                        4 => (left_x, top + 2.0 * ROW, true),
                        2 | 3 => (right_x, top + (i - 2) as f32 * ROW, false),
                        5 => (right_x, top + 2.0 * ROW, false),
                        _ => (left_x, top - ROW, true),
                    }
                }
                _ => {
                    let slots_h = SLOTS.len() as f32 * ROW;
                    // One column of icons; the numbers on the side away from the screen's edge
                    // (toward it beside the hotbar, which has room only to its left).
                    let (x, text_left, top) = match settings.position {
                        Position::HotbarLeft => (w / 2.0 - 91.0 - 29.0 - 4.0 - ICON, true, h - slots_h - 2.0),
                        Position::TopLeft => (2.0, false, 2.0),
                        Position::TopRight => (w - ICON - 2.0, true, 2.0),
                        Position::BottomLeft => (2.0, false, h - slots_h - 2.0),
                        _ => (w - ICON - 2.0, true, h - slots_h - 2.0),
                    };
                    // The arrows' row goes on the free side: above a bottom column, below a top one.
                    let y = if i == ARROWS {
                        if top > h / 2.0 { top - ROW } else { top + slots_h }
                    } else {
                        top + i as f32 * ROW
                    };
                    (x, y, text_left)
                }
            }
        };
        for (i, row) in state.rows.iter().enumerate() {
            let Some(stack) = &row.stack else { continue };
            let (icon_x, ry, text_left) = place(i);
            draw.gui_draw_item_with(stack, [icon_x, ry], Some(""));
            let text = row.text();
            if text.is_empty() {
                continue;
            }
            let tx = if text_left { icon_x - 2.0 - draw.text_width(text) } else { icon_x + ICON + 2.0 };
            draw.text(text, [tx, ry + 4.0], row.colour, true);
        }
    }
}
