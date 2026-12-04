//! Container Tooltip: the contents of a shulker box, chest, barrel… item drawn in its tooltip
//! (ShulkerBoxTooltip-like).
//!
//! An item part on the shulker boxes (`minecraft:shulker_boxes` tag) and the other containers
//! that keep their contents as an item (`minecraft:container` component) reserves space in the
//! tooltip and draws the items there:
//! * `full` mode: the container's own grid, empty slots included (9×3, 3×3, 5×1);
//! * `compact` mode: identical items merged, largest first, cut with a `+N` counter.
//!
//! A dyed shulker box tints the grid with its colour. The grid is worked out once per
//! container content and kept, so drawing allocates nothing each frame.
//!
//! Settings: `config/container_tooltip-client.toml` (mode, rows, tint), reloaded when saved.
//! Client-side only.

use std::sync::{Arc, Mutex};

use hp_container_preview::{
    compact, count_label_into, full_grid, rows_for, truncate, ContainerKind, DyeColor, Slotted, Stack, SLOT_PX,
};
use mod_api::{
    self, ClientHost, Config, ConfigKind, ConfigLoadingEvent, ConfigReloadingEvent, Host, HostSide, Hooks, ItemPart,
    ItemStack, RegisterConfigsEvent, Registrar, RegistrationContext, Tag, TooltipComponentDrawEvent,
    TooltipComponentEvent,
};

const MOD_ID: &str = "container_tooltip";
const CONTAINER: &str = "minecraft:container";
/// Space around the grid inside the tooltip.
const PADDING: f32 = 1.0;
const COMPACT_COLUMNS: usize = 9;

/// Items that keep a `minecraft:container` component, besides the shulker boxes, and their grid.
const OTHER_CONTAINERS: [(&str, ContainerKind); 7] = [
    ("minecraft:chest", ContainerKind::Chest),
    ("minecraft:trapped_chest", ContainerKind::Chest),
    ("minecraft:barrel", ContainerKind::Barrel),
    ("minecraft:dispenser", ContainerKind::Dispenser),
    ("minecraft:dropper", ContainerKind::Dispenser),
    ("minecraft:crafter", ContainerKind::Dispenser),
    ("minecraft:hopper", ContainerKind::Hopper),
];

const DEFAULT_CONFIG: &str = "\
# Container Tooltip (container_tooltip). Saved changes apply in game within a second.

# \"full\": the container's grid, empty slots included. \"compact\": identical items merged.
mode = \"full\"

# Compact mode: at most this many rows of 9 (the rest is counted in a \"+N\" cell).
compact_rows = 3

# Tint the grid with a dyed shulker box's colour: true or false.
tint = true
";

#[derive(Clone, Copy, PartialEq, Eq)]
struct Settings {
    compact: bool,
    compact_rows: usize,
    tint: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { compact: false, compact_rows: 3, tint: true }
    }
}

fn parse_settings(text: &str) -> Settings {
    let mut s = Settings::default();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim().trim_matches('"').trim();
        match key.trim() {
            "mode" => s.compact = value.eq_ignore_ascii_case("compact"),
            "compact_rows" => s.compact_rows = value.parse::<usize>().map_or(s.compact_rows, |n| n.clamp(1, 6)),
            "tint" => s.tint = value != "false",
            _ => {}
        }
    }
    s
}

/// What to draw for one container content, worked out once.
struct Layout {
    /// The `minecraft:container` value it was made from.
    source: Tag,
    settings: Settings,
    /// One stack per distinct item, which the cells point at.
    stacks: Vec<ItemStack>,
    /// Cells in reading order: a stack and the count to show, or an empty slot.
    cells: Vec<Option<(usize, u64)>>,
    columns: usize,
    rows: usize,
    /// Items hidden behind the `+N` cell (compact mode).
    hidden: u64,
    /// The dyed shulker box's colour (RGB).
    tint: Option<u32>,
}

impl Layout {
    fn size(&self) -> [f32; 2] {
        let w = self.columns as f32 * SLOT_PX as f32 + 2.0 * PADDING;
        let h = self.rows as f32 * SLOT_PX as f32 + 2.0 * PADDING;
        [w, h]
    }
}

struct Shared {
    settings: Mutex<Settings>,
    /// The last layout, for the tooltip shown now.
    layout: Mutex<Option<Layout>>,
}

/// The part attached to every container item.
struct Preview {
    shared: Arc<Shared>,
    kind: ContainerKind,
}

/// The `minecraft:container` component of a stack.
fn container_of(stack: &ItemStack) -> Option<&Tag> {
    let components = stack.components()?;
    components.as_nbt().iter().find(|(k, _)| k.to_string_lossy() == CONTAINER).map(|(_, v)| v)
}

fn int(tag: Option<&Tag>) -> Option<i64> {
    match tag? {
        Tag::Byte(n) => Some(i64::from(*n)),
        Tag::Short(n) => Some(i64::from(*n)),
        Tag::Int(n) => Some(i64::from(*n)),
        Tag::Long(n) => Some(*n),
        _ => None,
    }
}

impl Preview {
    fn build(&self, host: &dyn Host, stack: &ItemStack, source: &Tag, settings: Settings) -> Option<Layout> {
        let Tag::List(entries) = source else { return None };
        // Distinct stacks and the slots holding them.
        let mut stacks: Vec<ItemStack> = Vec::new();
        let mut slotted: Vec<Slotted<usize>> = Vec::new();
        for entry in entries {
            let Some(slot) = int(entry.get("slot")).and_then(|s| usize::try_from(s).ok()) else { continue };
            let Some(Tag::Compound(item)) = entry.get("item") else { continue };
            let Some(item) = ItemStack::from_nbt(host, item) else { continue };
            let count = item.count();
            if count == 0 {
                continue;
            }
            let index = match stacks.iter().position(|s| s.same_item(&item) && s.same_components(&item)) {
                Some(i) => i,
                None => {
                    stacks.push(item);
                    stacks.len() - 1
                }
            };
            slotted.push(Slotted { slot, stack: Stack { item: index, count } });
        }
        if slotted.is_empty() {
            return None;
        }
        let (cells, columns, rows, hidden) = if settings.compact {
            let merged = compact(&slotted);
            let (shown, hidden) = truncate(&merged, COMPACT_COLUMNS, settings.compact_rows);
            let mut cells: Vec<Option<(usize, u64)>> =
                merged[..shown].iter().map(|s| Some((s.item, u64::from(s.count)))).collect();
            if hidden > 0 {
                cells.push(None);
            }
            let columns = cells.len().clamp(1, COMPACT_COLUMNS);
            let rows = rows_for(cells.len(), COMPACT_COLUMNS).max(1);
            (cells, columns, rows, hidden)
        } else {
            let grid = full_grid(&slotted, self.kind);
            let cells = grid.iter().map(|c| c.map(|s| (s.item, u64::from(s.count)))).collect();
            let (columns, rows) = self.kind.grid();
            (cells, columns, rows, 0)
        };
        let tint = if settings.tint {
            DyeColor::from_shulker_id(&stack.item().id(host)).map(DyeColor::rgb)
        } else {
            None
        };
        Some(Layout { source: source.clone(), settings, stacks, cells, columns, rows, hidden, tint })
    }

    /// Runs `f` on the layout for `stack`, made again when its content or the settings changed.
    fn with_layout<R>(&self, host: &dyn Host, stack: &ItemStack, f: impl FnOnce(&Layout) -> R) -> Option<R> {
        let source = container_of(stack)?;
        let settings = self.shared.settings.lock().ok().map(|s| *s).unwrap_or_default();
        let mut cached = self.shared.layout.lock().ok()?;
        let fresh = cached.as_ref().is_some_and(|l| l.settings == settings && &l.source == source);
        if !fresh {
            *cached = self.build(host, stack, source, settings);
        }
        cached.as_ref().map(f)
    }
}

#[mod_api::horizon_part]
impl ItemPart for Preview {
    fn tooltip_component(&self, host: &dyn ClientHost, event: &mut TooltipComponentEvent<'_>) -> Option<[f32; 2]> {
        self.with_layout(host, event.stack, Layout::size)
    }

    fn tooltip_component_draw(&self, host: &dyn ClientHost, event: &mut TooltipComponentDrawEvent<'_>) {
        let draw = &mut *event.draw;
        let [ox, oy] = event.origin;
        self.with_layout(host, event.stack, |layout| {
            let slot = SLOT_PX as f32;
            let back = match layout.tint {
                Some(rgb) => 0x6000_0000 | (rgb & 0x00FF_FFFF),
                None => 0x4000_0000,
            };
            let mut label = [0u8; 8];
            for (i, cell) in layout.cells.iter().enumerate() {
                let x = ox + PADDING + (i % layout.columns) as f32 * slot;
                let y = oy + PADDING + (i / layout.columns) as f32 * slot;
                draw.fill([x, y, slot - 1.0, slot - 1.0], back);
                match cell {
                    Some((index, count)) => {
                        let Some(stack) = layout.stacks.get(*index) else { continue };
                        let text = if *count > 1 { Some(count_label_into(*count, &mut label)) } else { None };
                        draw.gui_draw_item_with(stack, [x + 1.0, y + 1.0], text);
                    }
                    // The `+N` cell after a cut list (compact mode); an empty slot otherwise.
                    None if layout.hidden > 0 && i + 1 == layout.cells.len() => {
                        let mut digits = [0u8; 8];
                        let n = count_label_into(layout.hidden, &mut digits);
                        let w = draw.text_width("+") + draw.text_width(n);
                        let tx = x + (slot - w) / 2.0;
                        draw.text("+", [tx, y + 5.0], 0xFFFF_FFFF, true);
                        draw.text(n, [tx + draw.text_width("+"), y + 5.0], 0xFFFF_FFFF, true);
                    }
                    None => {}
                }
            }
        });
    }
}

struct Mod {
    shared: Arc<Shared>,
}

impl Default for Mod {
    fn default() -> Self {
        Mod { shared: Arc::new(Shared { settings: Mutex::new(Settings::default()), layout: Mutex::new(None) }) }
    }
}

impl Mod {
    fn load_settings(&self, mod_id: &str, text: &str) {
        if mod_id == MOD_ID {
            if let Ok(mut s) = self.shared.settings.lock() {
                *s = parse_settings(text);
            }
        }
    }
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        r.item_part_tag("minecraft:shulker_boxes", Preview { shared: self.shared.clone(), kind: ContainerKind::ShulkerBox });
        for (id, kind) in OTHER_CONTAINERS {
            let key = r.item_key(id);
            r.item_part(key, Preview { shared: self.shared.clone(), kind });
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
}
