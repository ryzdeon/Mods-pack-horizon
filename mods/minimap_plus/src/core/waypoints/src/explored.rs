//! Sets of chunks, stored by region (32 × 32 chunks).
//!
//! Used for the world map (chunks the player has seen, saved per world and dimension) and
//! for the "new chunks" highlight (chunks first generated while the player watched).
//!
//! On disk, each region is one 128-byte file (1024 bits, row by row: bit `z * 32 + x`),
//! named by [`region_file_name`].

use std::collections::{HashMap, HashSet};

/// Chunks per region side.
pub const REGION_SIZE: i32 = 32;
/// Bytes of one region file.
pub const REGION_BYTES: usize = 128;

/// One region: 1024 bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Region([u64; 16]);

impl Region {
    fn bit(local_x: i32, local_z: i32) -> (usize, u64) {
        let i = (local_z * REGION_SIZE + local_x) as usize;
        (i / 64, 1u64 << (i % 64))
    }

    /// Bytes for the region file.
    pub fn to_bytes(&self) -> [u8; REGION_BYTES] {
        let mut out = [0u8; REGION_BYTES];
        for (i, word) in self.0.iter().enumerate() {
            out[i * 8..i * 8 + 8].copy_from_slice(&word.to_le_bytes());
        }
        out
    }

    /// Reads a region file. Returns `None` if the size is wrong.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != REGION_BYTES {
            return None;
        }
        let mut r = Region::default();
        for (i, word) in r.0.iter_mut().enumerate() {
            let mut b = [0u8; 8];
            b.copy_from_slice(&bytes[i * 8..i * 8 + 8]);
            *word = u64::from_le_bytes(b);
        }
        Some(r)
    }

    /// Number of chunks set.
    pub fn count(&self) -> u32 {
        self.0.iter().map(|w| w.count_ones()).sum()
    }
}

/// Region and local coordinates of a chunk.
pub fn split(chunk_x: i32, chunk_z: i32) -> ((i32, i32), (i32, i32)) {
    ((chunk_x >> 5, chunk_z >> 5), (chunk_x & 31, chunk_z & 31))
}

/// File name of a region, e.g. `r.-1.3.bin`.
pub fn region_file_name(region_x: i32, region_z: i32) -> String {
    format!("r.{region_x}.{region_z}.bin")
}

/// Parses a name made by [`region_file_name`].
pub fn parse_region_file_name(name: &str) -> Option<(i32, i32)> {
    let rest = name.strip_prefix("r.")?.strip_suffix(".bin")?;
    let (x, z) = rest.split_once('.')?;
    Some((x.parse().ok()?, z.parse().ok()?))
}

/// A set of chunks.
#[derive(Debug, Clone, Default)]
pub struct ChunkSet {
    regions: HashMap<(i32, i32), Region>,
    dirty: HashSet<(i32, i32)>,
}

impl ChunkSet {
    /// An empty set.
    pub fn new() -> Self {
        ChunkSet::default()
    }

    /// Adds a chunk. Returns true if it was not there yet.
    pub fn insert(&mut self, chunk_x: i32, chunk_z: i32) -> bool {
        let (region, (lx, lz)) = split(chunk_x, chunk_z);
        let (word, mask) = Region::bit(lx, lz);
        let r = self.regions.entry(region).or_default();
        if r.0[word] & mask != 0 {
            return false;
        }
        r.0[word] |= mask;
        self.dirty.insert(region);
        true
    }

    /// True if the chunk is in the set.
    pub fn contains(&self, chunk_x: i32, chunk_z: i32) -> bool {
        let (region, (lx, lz)) = split(chunk_x, chunk_z);
        let (word, mask) = Region::bit(lx, lz);
        self.regions.get(&region).is_some_and(|r| r.0[word] & mask != 0)
    }

    /// Adds every chunk within `radius` chunks (square) of a centre, e.g. the view distance.
    /// Returns how many were new.
    pub fn insert_square(&mut self, center_x: i32, center_z: i32, radius: i32) -> usize {
        let mut added = 0;
        for x in center_x - radius..=center_x + radius {
            for z in center_z - radius..=center_z + radius {
                added += usize::from(self.insert(x, z));
            }
        }
        added
    }

    /// Regions changed since the last [`ChunkSet::take_dirty`], with their file bytes.
    pub fn take_dirty(&mut self) -> Vec<((i32, i32), [u8; REGION_BYTES])> {
        let mut out: Vec<_> = self
            .dirty
            .drain()
            .filter_map(|k| self.regions.get(&k).map(|r| (k, r.to_bytes())))
            .collect();
        out.sort_by_key(|(k, _)| *k);
        out
    }

    /// Loads a region read from disk (merged with what is already there).
    pub fn load_region(&mut self, region_x: i32, region_z: i32, bytes: &[u8]) -> bool {
        let Some(loaded) = Region::from_bytes(bytes) else { return false };
        let r = self.regions.entry((region_x, region_z)).or_default();
        for (a, b) in r.0.iter_mut().zip(loaded.0) {
            *a |= b;
        }
        true
    }

    /// Total number of chunks.
    pub fn len(&self) -> usize {
        self.regions.values().map(|r| r.count() as usize).sum()
    }

    /// True if empty.
    pub fn is_empty(&self) -> bool {
        self.regions.values().all(|r| r.count() == 0)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn negative_coordinates_split_correctly() {
        assert_eq!(split(-1, -33), ((-1, -2), (31, 31)));
        assert_eq!(split(32, 0), ((1, 0), (0, 0)));
    }

    #[test]
    fn insert_contains_and_persist() {
        let mut s = ChunkSet::new();
        assert!(s.insert(-1, 5));
        assert!(!s.insert(-1, 5));
        assert!(s.contains(-1, 5));
        assert!(!s.contains(-2, 5));
        assert_eq!(s.insert_square(0, 0, 1), 9);
        assert_eq!(s.len(), 10);

        let dirty = s.take_dirty();
        assert!(s.take_dirty().is_empty());
        let mut back = ChunkSet::new();
        for ((rx, rz), bytes) in &dirty {
            assert!(back.load_region(*rx, *rz, bytes));
            let name = region_file_name(*rx, *rz);
            assert_eq!(parse_region_file_name(&name), Some((*rx, *rz)));
        }
        assert!(back.contains(-1, 5) && back.contains(1, 1));
        assert_eq!(back.len(), 10);
        assert!(!back.load_region(0, 0, &[0; 3]));
    }
}
