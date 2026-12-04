//! Voxel mesh of the outer skin layer (hat, jacket, sleeves, trousers).
//!
//! Each opaque pixel of an outer-layer face becomes a small cube sitting just outside the
//! body part, so the layer gets real depth. Faces hidden by the body part or by a
//! neighbouring cube are not emitted. Build the mesh once per skin (see [`skin_hash`]) and
//! reuse it every frame.
//!
//! 3D Skin Layers uses a licence that does not allow redistribution; this is an independent
//! implementation.
//!
//! # Coordinates
//! Box space of a body part, in skin pixels: `x` from 0 to `w` (left to right as seen from
//! the front), `y` from 0 to `h` (top to bottom), `z` from 0 to `d` (front to back). The
//! cubes occupy the one-pixel shell around that box. The renderer maps box space to the
//! model part. The orientation of each texture face (in particular the bottom face) follows
//! the usual Minecraft box layout and has to be checked visually in game.

/// A skin image (RGBA, 8 bits per channel, row by row).
#[derive(Debug, Clone, Copy)]
pub struct SkinImage<'a> {
    /// Width in pixels (64).
    pub width: u32,
    /// Height in pixels (64, or 32 for legacy skins).
    pub height: u32,
    /// `width × height × 4` bytes.
    pub rgba: &'a [u8],
}

impl SkinImage<'_> {
    fn alpha(&self, x: u32, y: u32) -> u8 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        let i = ((y * self.width + x) * 4 + 3) as usize;
        self.rgba.get(i).copied().unwrap_or(0)
    }

    /// True if the image has the expected size for its dimensions.
    pub fn is_valid(&self) -> bool {
        self.width == 64 && (self.height == 64 || self.height == 32) && self.rgba.len() == (self.width * self.height * 4) as usize
    }
}

/// Body part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    /// Head (hat layer).
    Head,
    /// Body (jacket).
    Body,
    /// Right arm (sleeve).
    RightArm,
    /// Left arm (sleeve).
    LeftArm,
    /// Right leg (trousers).
    RightLeg,
    /// Left leg (trousers).
    LeftLeg,
}

impl Part {
    /// All parts.
    pub const ALL: [Part; 6] = [Part::Head, Part::Body, Part::RightArm, Part::LeftArm, Part::RightLeg, Part::LeftLeg];
}

/// Size and texture origin of a part's outer layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
    /// Depth.
    pub d: u32,
    /// Texture origin X.
    pub u: u32,
    /// Texture origin Y.
    pub v: u32,
}

/// Outer-layer layout of a part, or `None` if a skin of this height has none
/// (64 × 32 legacy skins only have the hat).
pub fn layout(part: Part, slim_arms: bool, skin_height: u32) -> Option<Layout> {
    let arm = if slim_arms { 3 } else { 4 };
    let l = match part {
        Part::Head => Layout { w: 8, h: 8, d: 8, u: 32, v: 0 },
        Part::Body => Layout { w: 8, h: 12, d: 4, u: 16, v: 32 },
        Part::RightArm => Layout { w: arm, h: 12, d: 4, u: 40, v: 32 },
        Part::LeftArm => Layout { w: arm, h: 12, d: 4, u: 48, v: 48 },
        Part::RightLeg => Layout { w: 4, h: 12, d: 4, u: 0, v: 32 },
        Part::LeftLeg => Layout { w: 4, h: 12, d: 4, u: 0, v: 48 },
    };
    if skin_height < 64 && part != Part::Head {
        None
    } else {
        Some(l)
    }
}

/// One textured quad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quad {
    /// Corners, counter-clockwise seen from outside.
    pub corners: [[f32; 3]; 4],
    /// Outward normal.
    pub normal: [f32; 3],
    /// Texture coordinate (0.0–1.0) at the centre of the pixel that colours this cube.
    pub uv: [f32; 2],
}

const DIRS: [[i32; 3]; 6] = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]];

fn quad_for(cell: [i32; 3], dir: [i32; 3], uv: [f32; 2]) -> Quad {
    let [x, y, z] = cell.map(|c| c as f32);
    // Corners of the cube face, ordered counter-clockwise when seen along -dir.
    let corners = match dir {
        [1, 0, 0] => [[x + 1.0, y, z], [x + 1.0, y + 1.0, z], [x + 1.0, y + 1.0, z + 1.0], [x + 1.0, y, z + 1.0]],
        [-1, 0, 0] => [[x, y, z + 1.0], [x, y + 1.0, z + 1.0], [x, y + 1.0, z], [x, y, z]],
        [0, 1, 0] => [[x, y + 1.0, z], [x, y + 1.0, z + 1.0], [x + 1.0, y + 1.0, z + 1.0], [x + 1.0, y + 1.0, z]],
        [0, -1, 0] => [[x, y, z + 1.0], [x, y, z], [x + 1.0, y, z], [x + 1.0, y, z + 1.0]],
        [0, 0, 1] => [[x + 1.0, y, z + 1.0], [x + 1.0, y + 1.0, z + 1.0], [x, y + 1.0, z + 1.0], [x, y, z + 1.0]],
        _ => [[x, y, z], [x, y + 1.0, z], [x + 1.0, y + 1.0, z], [x + 1.0, y, z]],
    };
    Quad { corners, normal: dir.map(|c| c as f32), uv }
}

/// Builds the mesh of one part's outer layer. Pixels with alpha below `alpha_threshold`
/// (1–255) are left out.
pub fn build_part(skin: &SkinImage<'_>, l: Layout, alpha_threshold: u8) -> Vec<Quad> {
    let (w, h, d) = (l.w as i32, l.h as i32, l.d as i32);
    let size = [w + 2, h + 2, d + 2];
    // Occupancy of the box extended by one cell on each side; index with +1 offsets.
    let mut cells: Vec<Option<(u32, u32)>> = vec![None; (size[0] * size[1] * size[2]) as usize];
    let idx = |c: [i32; 3]| -> Option<usize> {
        let p = [c[0] + 1, c[1] + 1, c[2] + 1];
        if p.iter().zip(size).all(|(v, s)| *v >= 0 && *v < s) {
            Some(((p[2] * size[1] + p[1]) * size[0] + p[0]) as usize)
        } else {
            None
        }
    };
    let threshold = alpha_threshold.max(1);
    let mut place = |cell: [i32; 3], tu: u32, tv: u32| {
        if skin.alpha(tu, tv) >= threshold {
            if let Some(i) = idx(cell) {
                cells[i] = Some((tu, tv));
            }
        }
    };
    let (u, v) = (l.u, l.v);
    let (wu, hu, du) = (l.w, l.h, l.d);
    for s in 0..wu {
        for t in 0..hu {
            let (si, ti) = (s as i32, t as i32);
            place([si, ti, -1], u + du + s, v + du + t); // front
            place([w - 1 - si, ti, d], u + du + wu + du + s, v + du + t); // back
        }
    }
    for s in 0..du {
        for t in 0..hu {
            let (si, ti) = (s as i32, t as i32);
            place([-1, ti, d - 1 - si], u + s, v + du + t); // right side (x = 0)
            place([w, ti, si], u + du + wu + s, v + du + t); // left side (x = w)
        }
    }
    for s in 0..wu {
        for t in 0..du {
            let (si, ti) = (s as i32, t as i32);
            place([si, -1, d - 1 - ti], u + du + s, v + t); // top
            place([si, h, d - 1 - ti], u + du + wu + s, v + t); // bottom (orientation to check)
        }
    }

    let inside_box = |c: [i32; 3]| c[0] >= 0 && c[0] < w && c[1] >= 0 && c[1] < h && c[2] >= 0 && c[2] < d;
    let mut quads = Vec::new();
    for z in -1..=d {
        for y in -1..=h {
            for x in -1..=w {
                let cell = [x, y, z];
                let Some(Some((tu, tv))) = idx(cell).map(|i| cells[i]) else { continue };
                let uv = [(tu as f32 + 0.5) / skin.width as f32, (tv as f32 + 0.5) / skin.height as f32];
                for dir in DIRS {
                    let n = [x + dir[0], y + dir[1], z + dir[2]];
                    let occupied = idx(n).is_some_and(|i| cells[i].is_some());
                    if !occupied && !inside_box(n) {
                        quads.push(quad_for(cell, dir, uv));
                    }
                }
            }
        }
    }
    quads
}

/// Meshes of all parts that have an outer layer.
pub fn build_all(skin: &SkinImage<'_>, slim_arms: bool, alpha_threshold: u8) -> Vec<(Part, Vec<Quad>)> {
    if !skin.is_valid() {
        return Vec::new();
    }
    Part::ALL
        .iter()
        .filter_map(|p| layout(*p, slim_arms, skin.height).map(|l| (*p, build_part(skin, l, alpha_threshold))))
        .collect()
}

/// FNV-1a hash of the skin pixels, to cache meshes per skin.
pub fn skin_hash(rgba: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in rgba {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// True if a player at `distance` blocks should get the 3D layer (closer than `max_distance`).
pub fn within_render_distance(distance: f32, max_distance: f32) -> bool {
    distance.is_finite() && distance <= max_distance
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skin_with(pixels: &[(u32, u32)]) -> Vec<u8> {
        let mut rgba = vec![0u8; 64 * 64 * 4];
        for (x, y) in pixels {
            let i = ((y * 64 + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&[255, 0, 0, 255]);
        }
        rgba
    }

    fn head() -> Layout {
        layout(Part::Head, false, 64).unwrap_or(Layout { w: 8, h: 8, d: 8, u: 32, v: 0 })
    }

    #[test]
    fn single_pixel_gives_five_faces() {
        // Front face of the hat starts at (32 + 8, 0 + 8).
        let rgba = skin_with(&[(43, 11)]);
        let skin = SkinImage { width: 64, height: 64, rgba: &rgba };
        let q = build_part(&skin, head(), 1);
        assert_eq!(q.len(), 5, "the face against the head is hidden");
        assert!(q.iter().all(|q| q.corners.iter().all(|c| c[2] <= 0.0)), "cube sits in front of the head");
        assert!((q[0].uv[0] - 43.5 / 64.0).abs() < 1e-6);
    }

    #[test]
    fn neighbours_share_no_inner_faces() {
        let rgba = skin_with(&[(43, 11), (44, 11)]);
        let skin = SkinImage { width: 64, height: 64, rgba: &rgba };
        assert_eq!(build_part(&skin, head(), 1).len(), 8);
    }

    #[test]
    fn fully_opaque_hat() {
        let rgba = vec![255u8; 64 * 64 * 4];
        let skin = SkinImage { width: 64, height: 64, rgba: &rgba };
        // Per face: 64 outer faces + 32 edge faces.
        assert_eq!(build_part(&skin, head(), 1).len(), 6 * 96);
    }

    #[test]
    fn threshold_and_legacy_skins() {
        let mut rgba = skin_with(&[(43, 11)]);
        rgba[(11 * 64 + 43) * 4 + 3] = 100;
        let skin = SkinImage { width: 64, height: 64, rgba: &rgba };
        assert_eq!(build_part(&skin, head(), 128).len(), 0);
        assert_eq!(build_part(&skin, head(), 50).len(), 5);

        assert!(layout(Part::Body, false, 32).is_none());
        let legacy = vec![255u8; 64 * 32 * 4];
        let s = SkinImage { width: 64, height: 32, rgba: &legacy };
        let all = build_all(&s, false, 1);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].0, Part::Head);
        assert!(build_all(&SkinImage { width: 64, height: 64, rgba: &legacy }, false, 1).is_empty(), "size mismatch");
    }

    #[test]
    fn slim_arms_and_hash() {
        assert_eq!(layout(Part::LeftArm, true, 64).map(|l| l.w), Some(3));
        assert_ne!(skin_hash(&[1, 2, 3]), skin_hash(&[1, 2, 4]));
        assert!(within_render_distance(10.0, 16.0) && !within_render_distance(f32::NAN, 16.0));
    }
}
