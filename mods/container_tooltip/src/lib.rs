//! Container Tooltip: the contents of a shulker box, chest, barrel… item drawn in its tooltip
//! (ShulkerBoxTooltip-like).
//!
//! An item part on the shulker boxes (`minecraft:shulker_boxes` tag) and the other containers
//! that keep their contents as an item (`minecraft:container` component) reserves space in the
//! tooltip and draws the items there:
//! * `full` mode: the container's own grid, empty slots included (9×3, 3×3, 5×1);
//! * `compact` mode: identical items merged, largest first, cut with a `+N` counter.
//!
//! The grid sits on a panel drawn like an inventory (raised slots), in the shulker box's
//! colour, and the vanilla lines listing the first five stacks (`1 x Totem of Undying`,
//! `and 11 more...`) are taken out of the tooltip. The grid is worked out once per container
//! content and kept, so drawing allocates nothing each frame.
//!
//! Settings: `config/container_tooltip-client.toml` (mode, rows, colour, vanilla lines, key),
//! reloaded when saved.
//! Client-side only.

use std::sync::{Arc, Mutex};

use hp_container_preview::{
    compact, count_label_into, full_grid, rows_for, truncate, ContainerKind, DyeColor, Slotted, Stack, SLOT_PX,
};
use mod_api::{
    self, ClientHost, Config, ConfigKind, ConfigLoadingEvent, ConfigReloadingEvent, Host, HostSide, Hooks, ItemPart,
    ItemStack, ItemTooltipEvent, RegisterConfigsEvent, Registrar, RegistrationContext, Tag, Text,
    TooltipComponentDrawEvent, TooltipComponentEvent,
};
use mod_api::text::TextContent;

const MOD_ID: &str = "container_tooltip";
const CONTAINER: &str = "minecraft:container";
/// Panel border around the grid.
const PADDING: f32 = 3.0;
/// Vanilla's container grey, and the plain (undyed) shulker box's purple.
const PANEL_GREY: u32 = 0xC6C6C6;
const SHULKER_PURPLE: u32 = 0x976997;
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

# Draw the panel in the shulker box's colour: true or false (grey).
tint = true

# Take the vanilla lines listing the contents (\"1 x Totem of Undying\") out: true or false.
hide_vanilla_lines = true

# Show the preview only while a key is held: \"none\" (always), \"shift\", \"control\" or \"alt\".
preview_key = \"none\"
";

#[derive(Clone, Copy, PartialEq, Eq)]
struct Settings {
    compact: bool,
    compact_rows: usize,
    tint: bool,
    hide_vanilla_lines: bool,
    /// GLFW modifier bit that must be held (0: none).
    preview_key: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { compact: false, compact_rows: 3, tint: true, hide_vanilla_lines: true, preview_key: 0 }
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
            "hide_vanilla_lines" => s.hide_vanilla_lines = value != "false",
            "preview_key" => {
                s.preview_key = match value {
                    "shift" => 1,
                    "control" => 2,
                    "alt" => 4,
                    _ => 0,
                }
            }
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

fn opaque(rgb: u32) -> u32 {
    0xFF00_0000 | (rgb & 0x00FF_FFFF)
}

fn channels(rgb: u32) -> [f32; 3] {
    [((rgb >> 16) & 0xFF) as f32, ((rgb >> 8) & 0xFF) as f32, (rgb & 0xFF) as f32]
}

fn pack([r, g, b]: [f32; 3]) -> u32 {
    let c = |v: f32| v.round().clamp(0.0, 255.0) as u32;
    (c(r) << 16) | (c(g) << 8) | c(b)
}

/// Each channel times `k`.
fn scale(rgb: u32, k: f32) -> u32 {
    pack(channels(rgb).map(|v| v * k))
}

/// Halfway to white.
fn lighten(rgb: u32) -> u32 {
    pack(channels(rgb).map(|v| v + (255.0 - v) * 0.5))
}

/// A dye colour pulled toward white, so dark dyes still leave the panel readable.
fn soften(rgb: u32) -> u32 {
    pack(channels(rgb).map(|v| 0.35 * 255.0 + 0.65 * v))
}

/// `rgb` multiplied by `tint`, channel by channel.
fn shade(rgb: u32, tint: u32) -> u32 {
    let (a, b) = (channels(rgb), channels(tint));
    pack([a[0] * b[0] / 255.0, a[1] * b[1] / 255.0, a[2] * b[2] / 255.0])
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
        let tint = if settings.tint && self.kind == ContainerKind::ShulkerBox {
            Some(DyeColor::from_shulker_id(&stack.item().id(host)).map_or(SHULKER_PURPLE, DyeColor::rgb))
        } else {
            None
        };
        Some(Layout { source: source.clone(), settings, stacks, cells, columns, rows, hidden, tint })
    }

    /// Runs `f` on the layout for `stack`, made again when its content or the settings changed.
    fn with_layout<R>(&self, host: &dyn ClientHost, stack: &ItemStack, f: impl FnOnce(&Layout) -> R) -> Option<R> {
        let source = container_of(stack)?;
        let settings = self.shared.settings.lock().ok().map(|s| *s).unwrap_or_default();
        if settings.preview_key != 0 && host.modifiers().bits & settings.preview_key == 0 {
            return None;
        }
        let mut cached = self.shared.layout.lock().ok()?;
        let fresh = cached.as_ref().is_some_and(|l| l.settings == settings && &l.source == source);
        if !fresh {
            *cached = self.build(host as &dyn Host, stack, source, settings);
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
            // The panel, coloured, with a light top-left edge and a dark bottom-right edge.
            let base = layout.tint.map_or(PANEL_GREY, |rgb| shade(PANEL_GREY, soften(rgb)));
            let [pw, ph] = layout.size();
            draw.fill([ox, oy, pw, ph], opaque(base));
            draw.fill([ox, oy, pw - 1.0, 1.0], opaque(lighten(base)));
            draw.fill([ox, oy, 1.0, ph - 1.0], opaque(lighten(base)));
            draw.fill([ox + 1.0, oy + ph - 1.0, pw - 1.0, 1.0], opaque(scale(base, 0.55)));
            draw.fill([ox + pw - 1.0, oy + 1.0, 1.0, ph - 1.0], opaque(scale(base, 0.55)));
            let mut label = [0u8; 8];
            for (i, cell) in layout.cells.iter().enumerate() {
                let x = ox + PADDING + (i % layout.columns) as f32 * slot;
                let y = oy + PADDING + (i / layout.columns) as f32 * slot;
                // A sunken slot: dark top-left, light bottom-right, as vanilla's.
                draw.fill([x, y, slot, slot], opaque(lighten(base)));
                draw.fill([x, y, slot - 1.0, slot - 1.0], opaque(scale(base, 0.28)));
                draw.fill([x + 1.0, y + 1.0, slot - 2.0, slot - 2.0], opaque(scale(base, 0.70)));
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

/// Whether `line` is `pattern` (a translation with `%s` slots) with a number in the first
/// slot and anything in the others: `12 x Totem of Undying` for `%s x %s`.
fn matches_pattern(line: &str, pattern: &str) -> bool {
    let mut parts = pattern.split("%s");
    let Some(prefix) = parts.next() else { return false };
    let Some(mut rest) = line.strip_prefix(prefix) else { return false };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return false;
    }
    rest = &rest[digits..];
    match (parts.next(), parts.next()) {
        // `%s x %s`: the separator, then the name up to the suffix.
        (Some(sep), Some(suffix)) => rest.strip_prefix(sep).is_some_and(|r| r.ends_with(suffix)),
        // `and %s more...`: only a suffix.
        (Some(suffix), None) => rest == suffix,
        _ => rest.is_empty(),
    }
}

/// The plain text of a tooltip line, without allocating for a plain literal.
fn line_text<'a>(host: &dyn ClientHost, text: &'a Text) -> std::borrow::Cow<'a, str> {
    match &text.content {
        TextContent::Literal(s) if text.children.is_empty() => std::borrow::Cow::Borrowed(s.as_str()),
        _ => std::borrow::Cow::Owned(host.text_string(text).unwrap_or_default()),
    }
}

/// Takes vanilla's list of the first five stacks (and its `and N more...` line) out of `lines`.
fn remove_vanilla_lines(host: &dyn ClientHost, lines: &mut Vec<(Text, u32)>, stacks: usize) {
    if stacks == 0 {
        return;
    }
    let count = host.translate("item.container.item_count").unwrap_or_else(|| "%s x %s".to_owned());
    let more = host.translate("item.container.more_items").unwrap_or_else(|| "and %s more...".to_owned());
    let listed = stacks.min(5);
    let total = listed + usize::from(stacks > 5);
    if lines.len() < total {
        return;
    }
    // The block starts after the name (line 0).
    let start = (1..=lines.len() - total).find(|&i| {
        (i..i + listed).all(|j| matches_pattern(&line_text(host, &lines[j].0), &count))
            && (stacks <= 5 || matches_pattern(&line_text(host, &lines[i + listed].0), &more))
    });
    if let Some(i) = start {
        lines.drain(i..i + total);
    }
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn item_tooltip(&self, host: &dyn ClientHost, event: &mut ItemTooltipEvent<'_>) {
        let Some(Tag::List(entries)) = container_of(event.stack) else { return };
        let settings = self.shared.settings.lock().map(|s| *s).unwrap_or_default();
        // The lines stay when the preview is not shown (its key is not held).
        let shown = settings.preview_key == 0 || host.modifiers().bits & settings.preview_key != 0;
        if settings.hide_vanilla_lines && shown {
            remove_vanilla_lines(host, event.lines, entries.len());
        }
    }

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
