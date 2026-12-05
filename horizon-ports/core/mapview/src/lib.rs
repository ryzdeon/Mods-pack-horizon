//! A map of the explored world, as Xaero's maps draw it, independent of the game.
//!
//! * [`Tile`]: one chunk's 16 × 16 columns: the surface block's map colour (`MapColor.id`), its
//!   height and, over water, the water's depth.
//! * [`TileStore`]: the tiles known so far, by chunk, with the regions changed since the last
//!   save; [`TileStore::region_bytes`] and [`TileStore::load_region`] keep them on disk.
//! * [`render`]: an RGBA picture of a view (centre, blocks per pixel, north up or turned),
//!   with the map item's relief shading (lighter facing a lower north neighbour, darker
//!   facing a higher one; water by depth), and a round or square outline.

use std::collections::{HashMap, HashSet};

/// `MapColor` colours by id, as the game's table holds them (`MapColor.MATERIAL_COLORS`).
pub const MAP_COLORS: [u32; 62] = [
    0, 8368696, 16247203, 13092807, 16711680, 10526975, 10987431, 31744, 16777215, 10791096, 9923917, 7368816,
    4210943, 9402184, 16776437, 14188339, 11685080, 6724056, 15066419, 8375321, 15892389, 5000268, 10066329,
    5013401, 8339378, 3361970, 6704179, 6717235, 10040115, 1644825, 16445005, 6085589, 4882687, 55610, 8476209,
    7340544, 13742497, 10441252, 9787244, 7367818, 12223780, 6780213, 10505550, 3746083, 8874850, 5725276,
    8014168, 4996700, 4993571, 5001770, 9321518, 2430480, 12398641, 9715553, 6035741, 1474182, 3837580,
    5647422, 1356933, 6579300, 14200723, 8365974,
];
/// `MapColor.WATER`'s id.
pub const WATER: u8 = 12;
/// Columns on a chunk's side.
pub const CHUNK: i32 = 16;
/// Chunks on a region's side (a region file holds 32 × 32 chunks).
pub const REGION: i32 = 32;
/// Colour of ground no tile covers yet.
pub const UNKNOWN: [u8; 4] = [20, 20, 22, 200];
/// Colour of the outline.
pub const OUTLINE: [u8; 4] = [8, 8, 10, 255];

/// One chunk's columns, `z * 16 + x`.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    /// Map colour id of the surface block; 0 for a column not read.
    pub color: [u8; 256],
    /// Height of the surface (one above its top block).
    pub height: [i16; 256],
    /// Water depth over the floor, 0 when dry.
    pub depth: [u8; 256],
}

impl Default for Tile {
    fn default() -> Self {
        Tile { color: [0; 256], height: [0; 256], depth: [0; 256] }
    }
}

/// The chunk holding column `x` (or `z`), and the column's index within it.
pub fn split(v: i32) -> (i32, usize) {
    (v.div_euclid(CHUNK), usize::try_from(v.rem_euclid(CHUNK)).unwrap_or(0))
}

/// The region holding chunk `c`.
pub fn region_of(c: i32) -> i32 {
    c.div_euclid(REGION)
}

/// The known tiles.
#[derive(Debug, Default)]
pub struct TileStore {
    tiles: HashMap<(i32, i32), Tile>,
    dirty: HashSet<(i32, i32)>,
}

impl TileStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of known chunks.
    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    /// No chunk known.
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    /// Whether chunk (`cx`, `cz`) is known.
    pub fn has(&self, cx: i32, cz: i32) -> bool {
        self.tiles.contains_key(&(cx, cz))
    }

    /// Stores a chunk's tile; true when it changed what the map shows.
    pub fn put(&mut self, cx: i32, cz: i32, tile: Tile) -> bool {
        if self.tiles.get(&(cx, cz)) == Some(&tile) {
            return false;
        }
        self.tiles.insert((cx, cz), tile);
        self.dirty.insert((region_of(cx), region_of(cz)));
        true
    }

    /// The column at world (`x`, `z`): colour, height, depth.
    pub fn column(&self, x: i32, z: i32) -> Option<(u8, i16, u8)> {
        Lookup::new(self).column(x, z)
    }

    /// Regions changed since they were last taken, and forgets them.
    pub fn take_dirty(&mut self) -> Vec<(i32, i32)> {
        let mut out: Vec<_> = self.dirty.drain().collect();
        out.sort_unstable();
        out
    }

    /// A region's tiles as bytes: a 128-byte bitmap of the chunks present, then each present
    /// chunk in order (colours, heights little-endian, depths: 1024 bytes).
    pub fn region_bytes(&self, rx: i32, rz: i32) -> Vec<u8> {
        let mut map = [0u8; 128];
        let mut body = Vec::new();
        for i in 0..(REGION * REGION) {
            let (cx, cz) = (rx * REGION + i % REGION, rz * REGION + i / REGION);
            if let Some(t) = self.tiles.get(&(cx, cz)) {
                let i = usize::try_from(i).unwrap_or(0);
                map[i / 8] |= 1 << (i % 8);
                body.extend_from_slice(&t.color);
                for h in t.height {
                    body.extend_from_slice(&h.to_le_bytes());
                }
                body.extend_from_slice(&t.depth);
            }
        }
        let mut out = Vec::with_capacity(4 + 128 + body.len());
        out.extend_from_slice(b"HPM1");
        out.extend_from_slice(&map);
        out.extend_from_slice(&body);
        out
    }

    /// Reads bytes written by [`region_bytes`](Self::region_bytes); chunks already known are
    /// kept (they are newer). False for bytes it cannot read.
    pub fn load_region(&mut self, rx: i32, rz: i32, bytes: &[u8]) -> bool {
        let Some(rest) = bytes.strip_prefix(b"HPM1") else { return false };
        let Some((map, mut body)) = rest.split_at_checked(128) else { return false };
        for i in 0..(REGION * REGION) {
            let u = usize::try_from(i).unwrap_or(0);
            if map[u / 8] & (1 << (u % 8)) == 0 {
                continue;
            }
            let Some((chunk, next)) = body.split_at_checked(1024) else { return false };
            body = next;
            let (cx, cz) = (rx * REGION + i % REGION, rz * REGION + i / REGION);
            if self.tiles.contains_key(&(cx, cz)) {
                continue;
            }
            let mut t = Tile::default();
            t.color.copy_from_slice(&chunk[..256]);
            for (k, h) in t.height.iter_mut().enumerate() {
                *h = i16::from_le_bytes([chunk[256 + 2 * k], chunk[257 + 2 * k]]);
            }
            t.depth.copy_from_slice(&chunk[768..1024]);
            self.tiles.insert((cx, cz), t);
        }
        true
    }
}

/// Column reads that remember the last chunk: neighbouring pixels mostly fall in the same
/// chunk, so most reads skip the map lookup.
struct Lookup<'a> {
    store: &'a TileStore,
    last: Option<((i32, i32), Option<&'a Tile>)>,
}

impl<'a> Lookup<'a> {
    fn new(store: &'a TileStore) -> Self {
        Lookup { store, last: None }
    }

    fn column(&mut self, x: i32, z: i32) -> Option<(u8, i16, u8)> {
        let ((cx, ix), (cz, iz)) = (split(x), split(z));
        let tile = match self.last {
            Some((key, tile)) if key == (cx, cz) => tile,
            _ => {
                let tile = self.store.tiles.get(&(cx, cz));
                self.last = Some(((cx, cz), tile));
                tile
            }
        }?;
        let i = iz * 16 + ix;
        (tile.color[i] != 0).then(|| (tile.color[i], tile.height[i], tile.depth[i]))
    }
}

/// What a picture shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// World position at the picture's centre.
    pub x: f64,
    /// World z at the picture's centre.
    pub z: f64,
    /// Blocks per pixel (larger zooms out).
    pub blocks_per_pixel: f64,
    /// Turn with `yaw` (degrees, Minecraft's) so that forward is up; else north is up.
    pub rotate: bool,
    /// The player's yaw, used when `rotate`.
    pub yaw: f32,
    /// Round picture with an outline; else square with an outline.
    pub round: bool,
    /// Draw the outline.
    pub outline: bool,
    /// Relief shading (slopes lighter or darker, water by depth); flat colours otherwise.
    pub relief: bool,
}

impl View {
    /// The world's right and forward directions as the picture's x and up.
    fn axes(&self) -> ([f64; 2], [f64; 2]) {
        if !self.rotate {
            return ([1.0, 0.0], [0.0, -1.0]);
        }
        let (s, c) = f64::from(self.yaw).to_radians().sin_cos();
        ([-c, -s], [-s, c])
    }

    /// Where world (`x`, `z`) falls in a `w` × `h` picture, in pixels from its top left.
    pub fn to_pixel(&self, x: f64, z: f64, w: f64, h: f64) -> (f64, f64) {
        let (r, f) = self.axes();
        let (dx, dz) = (x - self.x, z - self.z);
        let u = (dx * r[0] + dz * r[1]) / self.blocks_per_pixel;
        let v = -(dx * f[0] + dz * f[1]) / self.blocks_per_pixel;
        (w / 2.0 + u, h / 2.0 + v)
    }

    /// The world position under pixel (`px`, `py`) of a `w` × `h` picture.
    pub fn to_world(&self, px: f64, py: f64, w: f64, h: f64) -> (f64, f64) {
        let (r, f) = self.axes();
        let (u, v) = (px - w / 2.0, py - h / 2.0);
        let bpp = self.blocks_per_pixel;
        (self.x + bpp * (u * r[0] - v * f[0]), self.z + bpp * (u * r[1] - v * f[1]))
    }
}

/// The map item's brightness step (0 darkest to 2 brightest) for a column.
fn brightness(color: u8, height: i16, north: Option<i16>, depth: u8, parity: i32) -> u8 {
    let parity = f64::from(parity & 1);
    if color == WATER {
        let diff = f64::from(depth) * 0.1 + parity * 0.2;
        return if diff < 0.5 {
            2
        } else if diff > 0.9 {
            0
        } else {
            1
        };
    }
    let north = north.unwrap_or(height);
    let diff = f64::from(height - north) * 4.0 / 5.0 + (parity - 0.5) * 0.4;
    if diff > 0.6 {
        2
    } else if diff < -0.6 {
        0
    } else {
        1
    }
}

/// `MapColor.getColorFromPackedId`: colour `id` at brightness step `b` (0–3), as RGBA.
pub fn shaded(id: u8, b: u8) -> [u8; 4] {
    let Some(&col) = MAP_COLORS.get(usize::from(id)).filter(|_| id != 0) else { return [0; 4] };
    let k = [180u32, 220, 255, 135][usize::from(b & 3)];
    let ch = |s: u32| u8::try_from((col >> s & 255) * k / 255).unwrap_or(255);
    [ch(16), ch(8), ch(0), 255]
}

/// Draws `view` into `out` (`w` × `h` RGBA, resized as needed). Returns how many pixels show
/// known ground.
pub fn render(store: &TileStore, view: &View, w: usize, h: usize, out: &mut Vec<u8>) -> usize {
    out.resize(w * h * 4, 0);
    let (wf, hf) = (w as f64, h as f64);
    let radius = wf.min(hf) / 2.0;
    let mut known = 0;
    // Two readers: one for the column, one for its north neighbour, each keeping its chunk.
    let (mut here, mut north_of) = (Lookup::new(store), Lookup::new(store));
    for j in 0..h {
        for i in 0..w {
            let o = (j * w + i) * 4;
            let (u, v) = (i as f64 + 0.5 - wf / 2.0, j as f64 + 0.5 - hf / 2.0);
            if view.round {
                let d = (u * u + v * v).sqrt();
                if d > radius {
                    out[o..o + 4].copy_from_slice(&[0; 4]);
                    continue;
                }
                if view.outline && d > radius - 1.5 {
                    out[o..o + 4].copy_from_slice(&OUTLINE);
                    continue;
                }
            } else if view.outline && (i == 0 || j == 0 || i == w - 1 || j == h - 1) {
                out[o..o + 4].copy_from_slice(&OUTLINE);
                continue;
            }
            let (wx, wz) = view.to_world(i as f64 + 0.5, j as f64 + 0.5, wf, hf);
            let (x, z) = (wx.floor() as i32, wz.floor() as i32);
            let rgba = match here.column(x, z) {
                Some((color, height, depth)) => {
                    known += 1;
                    let b = if view.relief {
                        let north = north_of.column(x, z - 1).map(|c| c.1);
                        brightness(color, height, north, depth, x + z)
                    } else {
                        1
                    };
                    shaded(color, b)
                }
                None => UNKNOWN,
            };
            out[o..o + 4].copy_from_slice(&rgba);
        }
    }
    known
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(color: u8, height: i16) -> Tile {
        Tile { color: [color; 256], height: [height; 256], depth: [0; 256] }
    }

    #[test]
    fn columns_and_negative_coordinates() {
        let mut s = TileStore::new();
        let mut t = flat(1, 64);
        t.color[15 * 16 + 15] = 11;
        assert!(s.put(-1, -1, t.clone()));
        assert!(!s.put(-1, -1, t), "same tile, no change");
        assert_eq!(s.column(-1, -1), Some((11, 64, 0)));
        assert_eq!(s.column(-16, -16), Some((1, 64, 0)));
        assert_eq!(s.column(0, 0), None);
        assert_eq!(s.take_dirty(), vec![(-1, -1)]);
        assert!(s.take_dirty().is_empty());
    }

    #[test]
    fn regions_round_trip() {
        let mut s = TileStore::new();
        let mut t = flat(WATER, -12);
        t.depth[3] = 7;
        s.put(33, 2, t.clone());
        s.put(40, 31, flat(2, 300));
        let bytes = s.region_bytes(1, 0);
        let mut back = TileStore::new();
        assert!(back.load_region(1, 0, &bytes));
        assert_eq!(back.len(), 2);
        assert_eq!(back.column(33 * 16 + 3, 2 * 16), Some((WATER, -12, 7)));
        assert!(!back.load_region(0, 0, b"nope"));
        assert!(!back.load_region(1, 0, &bytes[..bytes.len() - 1]), "truncated");
    }

    #[test]
    fn view_maps_both_ways() {
        let north_up = View { x: 100.0, z: 50.0, blocks_per_pixel: 2.0, rotate: false, yaw: 0.0, round: false, outline: false, relief: true };
        // North (-z) is up, east (+x) is right.
        assert_eq!(north_up.to_pixel(100.0, 30.0, 64.0, 64.0), (32.0, 22.0));
        assert_eq!(north_up.to_pixel(110.0, 50.0, 64.0, 64.0), (37.0, 32.0));
        let turned = View { rotate: true, yaw: 37.0, ..north_up };
        let (px, py) = turned.to_pixel(123.0, -8.0, 64.0, 64.0);
        let (x, z) = turned.to_world(px, py, 64.0, 64.0);
        assert!((x - 123.0).abs() < 1e-9 && (z + 8.0).abs() < 1e-9);
        // Facing south (yaw 0), what lies ahead (+z) is up.
        let south = View { rotate: true, yaw: 0.0, ..north_up };
        let (_, py) = south.to_pixel(100.0, 60.0, 64.0, 64.0);
        assert!(py < 32.0);
    }

    #[test]
    fn renders_known_ground_shaded_and_outlined() {
        let mut s = TileStore::new();
        s.put(0, 0, flat(1, 64));
        let view = View { x: 8.0, z: 8.0, blocks_per_pixel: 1.0, rotate: false, yaw: 0.0, round: false, outline: true, relief: true };
        let mut out = Vec::new();
        let known = render(&s, &view, 8, 8, &mut out);
        assert_eq!(known, 36, "the 6 x 6 inside the outline");
        assert_eq!(&out[0..4], &OUTLINE);
        let centre = &out[(4 * 8 + 4) * 4..(4 * 8 + 4) * 4 + 4];
        assert_eq!(centre[3], 255);
        assert!(centre[1] > centre[0], "grass is green");
        let far = View { x: 1000.0, ..view };
        render(&s, &far, 8, 8, &mut out);
        assert_eq!(&out[(4 * 8 + 4) * 4..(4 * 8 + 4) * 4 + 4], &UNKNOWN);
        let round = View { round: true, ..view };
        render(&s, &round, 8, 8, &mut out);
        assert_eq!(&out[0..4], &[0; 4], "corner outside the circle");
    }
}
