//! Layout of container contents for item tooltips (shulker boxes, chests, barrels, …).
//!
//! The game side provides the stacks (from the item's container data); this crate decides
//! what to draw: the full grid, or a compact list merging identical items, cut to a number
//! of rows with a "+N" counter, plus the tooltip size and the tint of a dyed shulker box.
//!
//! ShulkerBoxTooltip is MIT; this is an independent implementation.

use std::collections::HashMap;
use std::hash::Hash;

/// Size of one slot in the tooltip, in GUI pixels (as vanilla inventories).
pub const SLOT_PX: u32 = 18;

/// The 16 dye colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DyeColor {
    /// White.
    White,
    /// Orange.
    Orange,
    /// Magenta.
    Magenta,
    /// Light blue.
    LightBlue,
    /// Yellow.
    Yellow,
    /// Lime.
    Lime,
    /// Pink.
    Pink,
    /// Gray.
    Gray,
    /// Light gray.
    LightGray,
    /// Cyan.
    Cyan,
    /// Purple.
    Purple,
    /// Blue.
    Blue,
    /// Brown.
    Brown,
    /// Green.
    Green,
    /// Red.
    Red,
    /// Black.
    Black,
}

impl DyeColor {
    /// From the colour's id (`white`, `light_blue`, …).
    pub fn from_id(id: &str) -> Option<Self> {
        let id = id.strip_prefix("minecraft:").unwrap_or(id);
        Some(match id {
            "white" => DyeColor::White,
            "orange" => DyeColor::Orange,
            "magenta" => DyeColor::Magenta,
            "light_blue" => DyeColor::LightBlue,
            "yellow" => DyeColor::Yellow,
            "lime" => DyeColor::Lime,
            "pink" => DyeColor::Pink,
            "gray" => DyeColor::Gray,
            "light_gray" => DyeColor::LightGray,
            "cyan" => DyeColor::Cyan,
            "purple" => DyeColor::Purple,
            "blue" => DyeColor::Blue,
            "brown" => DyeColor::Brown,
            "green" => DyeColor::Green,
            "red" => DyeColor::Red,
            "black" => DyeColor::Black,
            _ => return None,
        })
    }

    /// Colour of a shulker box item id such as `minecraft:red_shulker_box`
    /// (`None` for the undyed `minecraft:shulker_box`).
    pub fn from_shulker_id(item_id: &str) -> Option<Self> {
        let id = item_id.strip_prefix("minecraft:").unwrap_or(item_id);
        Self::from_id(id.strip_suffix("_shulker_box")?)
    }

    /// Tint as `0xRRGGBB`: the dye's texture colour in vanilla (values to cross-check with
    /// the game data before release).
    pub fn rgb(self) -> u32 {
        match self {
            DyeColor::White => 0xF9FFFE,
            DyeColor::Orange => 0xF9801D,
            DyeColor::Magenta => 0xC74EBD,
            DyeColor::LightBlue => 0x3AB3DA,
            DyeColor::Yellow => 0xFED83D,
            DyeColor::Lime => 0x80C71F,
            DyeColor::Pink => 0xF38BAA,
            DyeColor::Gray => 0x474F52,
            DyeColor::LightGray => 0x9D9D97,
            DyeColor::Cyan => 0x169C9C,
            DyeColor::Purple => 0x8932B8,
            DyeColor::Blue => 0x3C44AA,
            DyeColor::Brown => 0x835432,
            DyeColor::Green => 0x5E7C16,
            DyeColor::Red => 0xB02E26,
            DyeColor::Black => 0x1D1D21,
        }
    }
}

/// Grid shape of a container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerKind {
    /// Shulker box: 9 × 3.
    ShulkerBox,
    /// Chest, trapped chest: 9 × 3.
    Chest,
    /// Barrel: 9 × 3.
    Barrel,
    /// Dispenser, dropper, crafter: 3 × 3.
    Dispenser,
    /// Hopper: 5 × 1.
    Hopper,
}

impl ContainerKind {
    /// Columns and rows.
    pub fn grid(self) -> (usize, usize) {
        match self {
            ContainerKind::ShulkerBox | ContainerKind::Chest | ContainerKind::Barrel => (9, 3),
            ContainerKind::Dispenser => (3, 3),
            ContainerKind::Hopper => (5, 1),
        }
    }

    /// Number of slots.
    pub fn slots(self) -> usize {
        let (c, r) = self.grid();
        c * r
    }
}

/// An item stack. `K` identifies "the same item" (id plus whatever data must match).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stack<K> {
    /// Item key.
    pub item: K,
    /// Count.
    pub count: u32,
}

/// A stack in a given slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slotted<K> {
    /// Slot index.
    pub slot: usize,
    /// The stack.
    pub stack: Stack<K>,
}

/// The full grid: one entry per slot, `None` for empty slots. Slots beyond the container
/// size and empty stacks are ignored; if two stacks claim a slot, the first wins.
pub fn full_grid<K>(slots: &[Slotted<K>], kind: ContainerKind) -> Vec<Option<&Stack<K>>> {
    let mut grid: Vec<Option<&Stack<K>>> = vec![None; kind.slots()];
    for s in slots {
        if s.stack.count == 0 {
            continue;
        }
        if let Some(cell) = grid.get_mut(s.slot) {
            if cell.is_none() {
                *cell = Some(&s.stack);
            }
        }
    }
    grid
}

/// Compact list: identical items merged, largest total first, ties in slot order.
pub fn compact<K: Clone + Eq + Hash>(slots: &[Slotted<K>]) -> Vec<Stack<K>> {
    let mut totals: HashMap<&K, (u64, usize)> = HashMap::new();
    for s in slots.iter().filter(|s| s.stack.count > 0) {
        let e = totals.entry(&s.stack.item).or_insert((0, s.slot));
        e.0 += u64::from(s.stack.count);
        e.1 = e.1.min(s.slot);
    }
    let mut out: Vec<(Stack<K>, usize)> = totals
        .into_iter()
        .map(|(k, (n, first))| (Stack { item: k.clone(), count: u32::try_from(n).unwrap_or(u32::MAX) }, first))
        .collect();
    out.sort_by(|a, b| b.0.count.cmp(&a.0.count).then(a.1.cmp(&b.1)));
    out.into_iter().map(|(s, _)| s).collect()
}

/// Cuts a list to `max_rows` rows of `columns`. When something is cut, the last cell is kept
/// free for a "+N" counter. Returns how many entries to show and how many items (in total
/// count) are hidden.
pub fn truncate<K>(stacks: &[Stack<K>], columns: usize, max_rows: usize) -> (usize, u64) {
    let capacity = columns.max(1) * max_rows;
    if stacks.len() <= capacity {
        return (stacks.len(), 0);
    }
    let shown = capacity.saturating_sub(1);
    let hidden = stacks[shown..].iter().map(|s| u64::from(s.count)).sum();
    (shown, hidden)
}

/// Rows needed to show `entries` in `columns`.
pub fn rows_for(entries: usize, columns: usize) -> usize {
    entries.div_ceil(columns.max(1))
}

/// Tooltip content size in GUI pixels for a grid, with `padding` around it.
pub fn tooltip_size(columns: usize, rows: usize, padding: u32) -> (u32, u32) {
    let c = u32::try_from(columns).unwrap_or(u32::MAX);
    let r = u32::try_from(rows).unwrap_or(u32::MAX);
    (c.saturating_mul(SLOT_PX).saturating_add(2 * padding), r.saturating_mul(SLOT_PX).saturating_add(2 * padding))
}

/// Short count label as drawn on a slot: `1`–`999`, then `1.2k`, `12k`, `1.2M` (cut, not
/// rounded up: 9 999 is `9.9k`).
pub fn count_label(count: u64) -> String {
    let mut buf = [0u8; 8];
    count_label_into(count, &mut buf).to_owned()
}

/// [`count_label`] written into `buf`, without allocating (for drawing every frame).
pub fn count_label_into(count: u64, buf: &mut [u8; 8]) -> &str {
    use std::io::Write;
    let mut cursor = std::io::Cursor::new(&mut buf[..]);
    let _ = match count {
        0..=999 => write!(cursor, "{count}"),
        1_000..=9_999 => write!(cursor, "{}.{}k", count / 1_000, count % 1_000 / 100),
        10_000..=999_999 => write!(cursor, "{}k", count / 1_000),
        // Clamped to fit the buffer: anything above shows as 9999.9M.
        _ => {
            let count = count.min(9_999_999_999);
            write!(cursor, "{}.{}M", count / 1_000_000, count % 1_000_000 / 100_000)
        }
    };
    let len = usize::try_from(cursor.position()).unwrap_or(0);
    std::str::from_utf8(&buf[..len]).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn count_labels() {
        let mut buf = [0u8; 8];
        for (n, label) in [
            (0u64, "0"),
            (999, "999"),
            (1_000, "1.0k"),
            (1_234, "1.2k"),
            (9_999, "9.9k"),
            (12_345, "12k"),
            (1_250_000, "1.2M"),
            (u64::MAX, "9999.9M"),
        ] {
            assert_eq!(count_label_into(n, &mut buf), label, "{n}");
        }
    }

    fn st(slot: usize, item: &'static str, count: u32) -> Slotted<&'static str> {
        Slotted { slot, stack: Stack { item, count } }
    }

    #[test]
    fn grid_places_stacks_by_slot() {
        let slots = [st(0, "dirt", 64), st(26, "stone", 1), st(27, "ignored", 1), st(5, "air", 0)];
        let g = full_grid(&slots, ContainerKind::ShulkerBox);
        assert_eq!(g.len(), 27);
        assert_eq!(g[0].map(|s| s.item), Some("dirt"));
        assert_eq!(g[26].map(|s| s.count), Some(1));
        assert!(g[5].is_none());
        assert_eq!(full_grid(&slots, ContainerKind::Hopper).len(), 5);
    }

    #[test]
    fn compact_merges_and_sorts() {
        let slots = [st(3, "stone", 10), st(1, "dirt", 64), st(2, "stone", 60), st(0, "torch", 70)];
        let v: Vec<_> = compact(&slots).iter().map(|s| (s.item, s.count)).collect();
        // Equal totals keep slot order: torch (slot 0) before stone (first in slot 2).
        assert_eq!(v, vec![("torch", 70), ("stone", 70), ("dirt", 64)]);
    }

    #[test]
    fn truncation_keeps_a_cell_for_the_counter() {
        let stacks: Vec<Stack<u32>> = (0..20).map(|i| Stack { item: i, count: 2 }).collect();
        assert_eq!(truncate(&stacks, 9, 3), (20, 0));
        assert_eq!(truncate(&stacks, 9, 2), (17, 6));
        assert_eq!(rows_for(17, 9), 2);
        assert_eq!(rows_for(0, 9), 0);
    }

    #[test]
    fn sizes_labels_and_colours() {
        assert_eq!(tooltip_size(9, 3, 4), (170, 62));
        assert_eq!(count_label(64), "64");
        assert_eq!(count_label(1_234), "1.2k");
        assert_eq!(count_label(64_000), "64k");
        assert_eq!(count_label(2_500_000), "2.5M");
        assert_eq!(DyeColor::from_shulker_id("minecraft:light_blue_shulker_box"), Some(DyeColor::LightBlue));
        assert_eq!(DyeColor::from_shulker_id("minecraft:shulker_box"), None);
        assert_eq!(DyeColor::Red.rgb(), 0xB02E26);
        assert_eq!(ContainerKind::Dispenser.slots(), 9);
    }
}
