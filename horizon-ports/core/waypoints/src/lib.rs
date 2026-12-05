//! Shared core of the map mods (minimap, world map, XaeroPlus-like extras).
//!
//! * [`store`]: waypoints per world or server, death waypoints, search and sort, TOML files;
//! * [`explored`]: which chunks were seen (world map) or are new (new-chunk highlight);
//! * [`geometry`]: placing things on a round or square minimap, with or without rotation.
//!
//! Xaero's mods are "All Rights Reserved": this is an independent implementation of the
//! behaviour, with its own file formats.

pub mod explored;
pub mod file;
pub mod geometry;
pub mod store;

pub use store::{BlockPos, SortBy, Waypoint, WaypointKind, WaypointStore, WorldKey};

/// The 16 Minecraft text colours (`0xRRGGBB`), handy as a waypoint palette.
pub const PALETTE: [u32; 16] = [
    0x000000, 0x0000AA, 0x00AA00, 0x00AAAA, 0xAA0000, 0xAA00AA, 0xFFAA00, 0xAAAAAA, 0x555555, 0x5555FF, 0x55FF55,
    0x55FFFF, 0xFF5555, 0xFF55FF, 0xFFFF55, 0xFFFFFF,
];

/// Dimension ids used for coordinate conversion.
pub mod dimension {
    /// The overworld.
    pub const OVERWORLD: &str = "minecraft:overworld";
    /// The Nether (coordinates divided by 8).
    pub const NETHER: &str = "minecraft:the_nether";
    /// The End.
    pub const END: &str = "minecraft:the_end";
}

/// Horizontal scale of a dimension relative to the overworld (8 for the Nether, 1 otherwise).
pub fn coordinate_scale(dimension: &str) -> f64 {
    if dimension == dimension::NETHER {
        8.0
    } else {
        1.0
    }
}

/// Converts a horizontal position between dimensions (Nether ↔ overworld use a 1:8 ratio).
/// The Y coordinate is unchanged.
pub fn convert_position(pos: BlockPos, from: &str, to: &str) -> BlockPos {
    let factor = coordinate_scale(from) / coordinate_scale(to);
    let conv = |v: i32| ((v as f64) * factor).floor() as i32;
    BlockPos { x: conv(pos.x), y: pos.y, z: conv(pos.z) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nether_conversion() {
        let p = BlockPos { x: 800, y: 64, z: -803 };
        assert_eq!(convert_position(p, dimension::OVERWORLD, dimension::NETHER), BlockPos { x: 100, y: 64, z: -101 });
        let n = BlockPos { x: 100, y: 64, z: -101 };
        assert_eq!(convert_position(n, dimension::NETHER, dimension::OVERWORLD), BlockPos { x: 800, y: 64, z: -808 });
        assert_eq!(convert_position(p, dimension::OVERWORLD, dimension::END), p);
    }
}
