//! OptiFine connected textures (CTM): reading `optifine/ctm/**/*.properties` files and
//! choosing which rule applies to a block face.
//!
//! Follows OptiFine's documentation (`OptiFineDoc/doc/ctm.properties`). Not done here:
//! the tile index of each connection case for the `ctm`, `horizontal`, `vertical`, `top`,
//! `repeat` and `overlay` methods. It depends on the tile order of OptiFine's CTM template,
//! which still has to be checked against the official template before being written.
//!
//! Continuity is LGPL-3.0; this is an independent implementation from the format docs.

use std::collections::BTreeMap;

use hp_props::{in_ranges, parse_bool, parse_ranges, split_list, IntRange, Properties};

/// How replacement tiles are chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    /// Standard 8-way, 47 tiles.
    Ctm,
    /// Compact 8-way, 5 tiles (plus optional replacements).
    CtmCompact,
    /// Left and right neighbours.
    Horizontal,
    /// Above and below.
    Vertical,
    /// Horizontal, then vertical.
    HorizontalVertical,
    /// Vertical, then horizontal.
    VerticalHorizontal,
    /// Block above only.
    Top,
    /// Random tile.
    Random,
    /// Fixed pattern repeated over large areas.
    Repeat,
    /// One fixed tile.
    Fixed,
    /// Transition overlay, 17 tiles.
    Overlay,
    /// Overlay variant of `ctm`.
    OverlayCtm,
    /// Overlay variant of `random`.
    OverlayRandom,
    /// Overlay variant of `repeat`.
    OverlayRepeat,
    /// Overlay variant of `fixed`.
    OverlayFixed,
}

impl Method {
    /// Parses the `method` value.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim() {
            "ctm" => Method::Ctm,
            "ctm_compact" => Method::CtmCompact,
            "horizontal" => Method::Horizontal,
            "vertical" => Method::Vertical,
            "horizontal+vertical" => Method::HorizontalVertical,
            "vertical+horizontal" => Method::VerticalHorizontal,
            "top" => Method::Top,
            "random" => Method::Random,
            "repeat" => Method::Repeat,
            "fixed" => Method::Fixed,
            "overlay" => Method::Overlay,
            "overlay_ctm" => Method::OverlayCtm,
            "overlay_random" => Method::OverlayRandom,
            "overlay_repeat" => Method::OverlayRepeat,
            "overlay_fixed" => Method::OverlayFixed,
            _ => return None,
        })
    }

    /// True for the overlay methods.
    pub fn is_overlay(self) -> bool {
        matches!(
            self,
            Method::Overlay | Method::OverlayCtm | Method::OverlayRandom | Method::OverlayRepeat | Method::OverlayFixed
        )
    }

    /// True for methods that look at neighbouring blocks.
    pub fn connects(self) -> bool {
        matches!(
            self,
            Method::Ctm
                | Method::CtmCompact
                | Method::Horizontal
                | Method::Vertical
                | Method::HorizontalVertical
                | Method::VerticalHorizontal
                | Method::Top
                | Method::Overlay
                | Method::OverlayCtm
        )
    }

    /// Number of tiles the method needs, as documented.
    pub fn tile_count(self, width: u32, height: u32) -> TileCount {
        match self {
            Method::Ctm | Method::OverlayCtm => TileCount::Exactly(47),
            Method::CtmCompact => TileCount::AtLeast(5),
            Method::Horizontal => TileCount::Exactly(4),
            Method::Overlay => TileCount::Exactly(17),
            Method::Top | Method::Fixed | Method::OverlayFixed => TileCount::Exactly(1),
            Method::Repeat | Method::OverlayRepeat => TileCount::Exactly(width as usize * height as usize),
            // The documentation gives no count for these.
            Method::Vertical
            | Method::HorizontalVertical
            | Method::VerticalHorizontal
            | Method::Random
            | Method::OverlayRandom => TileCount::AtLeast(1),
        }
    }
}

/// Required number of tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileCount {
    /// Exactly this many.
    Exactly(usize),
    /// At least this many.
    AtLeast(usize),
}

impl TileCount {
    /// True if `n` tiles satisfy the requirement.
    pub fn accepts(self, n: usize) -> bool {
        match self {
            TileCount::Exactly(k) => n == k,
            TileCount::AtLeast(k) => n >= k,
        }
    }
}

/// One replacement tile.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Tile {
    /// Texture path relative to `assets/minecraft`, or `namespace:path`.
    Texture(String),
    /// `<skip>`: no tile, continue with the next rule.
    Skip,
    /// `<default>`: the block's normal texture.
    Default,
}

/// Expands a `tiles` value. `dir` is the folder of the properties file, relative to
/// `assets/minecraft` (e.g. `optifine/ctm/glass`).
pub fn parse_tiles(value: &str, dir: &str) -> Vec<Tile> {
    let in_dir = |name: &str| -> String {
        let file = if name.ends_with(".png") { name.to_owned() } else { format!("{name}.png") };
        if dir.is_empty() {
            file
        } else {
            format!("{dir}/{file}")
        }
    };
    let mut out = Vec::new();
    for token in split_list(value) {
        match token {
            "<skip>" => out.push(Tile::Skip),
            "<default>" => out.push(Tile::Default),
            t if t.contains('/') || t.contains(':') => {
                out.push(Tile::Texture(if t.ends_with(".png") { t.to_owned() } else { format!("{t}.png") }))
            }
            t => {
                let range = t.split_once('-').and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)));
                match range {
                    Some((a, b)) if a <= b && b - a < 4096 => {
                        for i in a..=b {
                            out.push(Tile::Texture(in_dir(&i.to_string())));
                        }
                    }
                    _ => out.push(Tile::Texture(in_dir(t))),
                }
            }
        }
    }
    out
}

/// A block id with optional state properties: `<namespace:>name<:prop=v1,v2:prop2=v>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockMatcher {
    /// Namespace (`minecraft` when omitted).
    pub namespace: String,
    /// Block name.
    pub name: String,
    /// Required properties: each must have one of the listed values.
    pub properties: Vec<(String, Vec<String>)>,
}

impl BlockMatcher {
    /// Parses one entry of `matchBlocks`.
    pub fn parse(entry: &str) -> Option<Self> {
        let parts: Vec<&str> = entry.trim().split(':').collect();
        let (namespace, name, rest) = match parts.as_slice() {
            [] | [""] => return None,
            [name] => ("minecraft", *name, &parts[1..]),
            [first, second, ..] if !second.contains('=') => (*first, *second, &parts[2..]),
            [name, ..] => ("minecraft", *name, &parts[1..]),
        };
        if name.is_empty() || name.contains('=') {
            return None;
        }
        let mut properties = Vec::new();
        for p in rest {
            let (k, v) = p.split_once('=')?;
            properties.push((k.trim().to_owned(), v.split(',').map(|s| s.trim().to_owned()).collect()));
        }
        Some(BlockMatcher { namespace: namespace.to_owned(), name: name.to_owned(), properties })
    }

    /// True if the block matches. `state` returns the value of a block state property.
    pub fn matches(&self, block_id: &str, state: &dyn Fn(&str) -> Option<String>) -> bool {
        let (ns, name) = block_id.split_once(':').unwrap_or(("minecraft", block_id));
        ns == self.namespace
            && name == self.name
            && self
                .properties
                .iter()
                .all(|(k, values)| state(k).is_some_and(|v| values.contains(&v)))
    }
}

/// Block faces, as a bit set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Faces(pub u8);

/// One block face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    /// −y.
    Bottom,
    /// +y.
    Top,
    /// −z.
    North,
    /// +z.
    South,
    /// −x.
    West,
    /// +x.
    East,
}

impl Face {
    fn bit(self) -> u8 {
        1 << (self as u8)
    }

    /// The opposite face.
    pub fn opposite(self) -> Face {
        match self {
            Face::Bottom => Face::Top,
            Face::Top => Face::Bottom,
            Face::North => Face::South,
            Face::South => Face::North,
            Face::West => Face::East,
            Face::East => Face::West,
        }
    }
}

impl Faces {
    /// Every face.
    pub const ALL: Faces = Faces(0b11_1111);

    /// Parses the `faces` value.
    pub fn parse(value: &str) -> Option<Self> {
        let mut bits = 0u8;
        for t in split_list(value) {
            bits |= match t {
                "bottom" => Face::Bottom.bit(),
                "top" => Face::Top.bit(),
                "north" => Face::North.bit(),
                "south" => Face::South.bit(),
                "west" => Face::West.bit(),
                "east" => Face::East.bit(),
                "sides" => Face::North.bit() | Face::South.bit() | Face::West.bit() | Face::East.bit(),
                "all" => Faces::ALL.0,
                _ => return None,
            };
        }
        Some(Faces(bits))
    }

    /// True if the face is in the set.
    pub fn contains(self, f: Face) -> bool {
        self.0 & f.bit() != 0
    }
}

/// How two blocks decide to connect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connect {
    /// Same block id.
    Block,
    /// Same tile texture.
    Tile,
    /// Same block state.
    State,
}

/// Face symmetry for `random` and `repeat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Symmetry {
    /// Faces chosen independently.
    #[default]
    None,
    /// Opposite faces share a choice.
    Opposite,
    /// All faces share a choice.
    All,
}

/// Render layer of an overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layer {
    /// Cutout (default).
    #[default]
    Cutout,
    /// Translucent.
    Translucent,
}

/// One parsed CTM rule.
#[derive(Debug, Clone, PartialEq)]
pub struct CtmRule {
    /// Path of the properties file, relative to `assets/minecraft`.
    pub path: String,
    /// Method.
    pub method: Method,
    /// Tiles.
    pub tiles: Vec<Tile>,
    /// Tiles this rule applies to.
    pub match_tiles: Vec<String>,
    /// Blocks this rule applies to.
    pub match_blocks: Vec<BlockMatcher>,
    /// Priority among rules matching the same block (default 0).
    pub weight: i32,
    /// Explicit connect type, if given.
    pub connect: Option<Connect>,
    /// Faces.
    pub faces: Faces,
    /// Biome ids (empty = all).
    pub biomes: Vec<String>,
    /// Height ranges (empty = all).
    pub heights: Vec<IntRange>,
    /// Show seams on inner edges.
    pub inner_seams: bool,
    /// Weights of the random tiles (empty = equal).
    pub weights: Vec<u32>,
    /// Extra rounds of the random function, 0 to 9.
    pub random_loops: u8,
    /// Face symmetry.
    pub symmetry: Symmetry,
    /// Share random choices across multi-block objects.
    pub linked: bool,
    /// Pattern width (`repeat`).
    pub width: u32,
    /// Pattern height (`repeat`).
    pub height: u32,
    /// `ctm.<case>=<tile index>` replacements (`ctm_compact`).
    pub compact_replacements: BTreeMap<u8, usize>,
    /// Overlay: connect only to blocks using these tiles.
    pub connect_tiles: Vec<String>,
    /// Overlay: connect only to these blocks.
    pub connect_blocks: Vec<BlockMatcher>,
    /// Overlay tint index (−1 = none).
    pub tint_index: i32,
    /// Overlay tint block.
    pub tint_block: Option<BlockMatcher>,
    /// Overlay layer.
    pub layer: Layer,
    /// Custom name of the block entity, for nameable blocks.
    pub name: Option<String>,
}

impl CtmRule {
    /// Parses a properties file. `path` is relative to `assets/minecraft`
    /// (e.g. `optifine/ctm/glass/glass.properties`). Returns every problem found.
    pub fn parse(path: &str, text: &str) -> Result<Self, Vec<String>> {
        let p = Properties::parse(text);
        let mut errors = Vec::new();
        let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
        let stem = file.strip_suffix(".properties").unwrap_or(file);

        let method = match p.get_nonempty("method") {
            Some(m) => Method::parse(m).unwrap_or_else(|| {
                errors.push(format!("unknown method {m}"));
                Method::Fixed
            }),
            None => {
                errors.push("missing method".into());
                Method::Fixed
            }
        };

        let mut match_tiles: Vec<String> =
            p.get("matchTiles").map(|v| split_list(v).map(str::to_owned).collect()).unwrap_or_default();
        let mut match_blocks = Vec::new();
        if let Some(v) = p.get("matchBlocks") {
            for e in split_list(v) {
                match BlockMatcher::parse(e) {
                    Some(b) => match_blocks.push(b),
                    None => errors.push(format!("bad block {e}")),
                }
            }
        }
        if !p.contains("matchTiles") && !p.contains("matchBlocks") {
            match stem.strip_prefix("block_") {
                Some(block) => match BlockMatcher::parse(block) {
                    Some(b) => match_blocks.push(b),
                    None => errors.push(format!("bad block in file name {stem}")),
                },
                None => match_tiles.push(stem.to_owned()),
            }
        }

        let width = p.get_nonempty("width").and_then(|v| v.parse().ok()).unwrap_or(0);
        let height = p.get_nonempty("height").and_then(|v| v.parse().ok()).unwrap_or(0);
        if matches!(method, Method::Repeat | Method::OverlayRepeat) && (width == 0 || height == 0) {
            errors.push("repeat needs width and height".into());
        }

        let tiles = p.get_nonempty("tiles").map(|v| parse_tiles(v, dir)).unwrap_or_default();
        if tiles.is_empty() {
            errors.push("missing tiles".into());
        } else if !method.tile_count(width, height).accepts(tiles.len()) {
            errors.push(format!("{:?} cannot use {} tiles", method, tiles.len()));
        }
        if method.is_overlay() && tiles.contains(&Tile::Default) {
            errors.push("overlay methods cannot use <default>".into());
        }

        let mut weights = Vec::new();
        if let Some(v) = p.get_nonempty("weights") {
            for w in split_list(v) {
                match w.parse::<u32>() {
                    Ok(n) => weights.push(n),
                    Err(_) => errors.push(format!("bad weight {w}")),
                }
            }
            if weights.len() != tiles.len() {
                errors.push("weights and tiles differ in length".into());
            }
        }

        let heights = match p.get_nonempty("heights") {
            Some(v) => parse_ranges(v).unwrap_or_else(|e| {
                errors.push(e);
                Vec::new()
            }),
            None => {
                let min = p.get_nonempty("minHeight").and_then(|v| v.parse().ok());
                let max = p.get_nonempty("maxHeight").and_then(|v| v.parse().ok());
                match (min, max) {
                    (None, None) => Vec::new(),
                    (a, b) => vec![IntRange { min: a.unwrap_or(i32::MIN), max: b.unwrap_or(i32::MAX) }],
                }
            }
        };

        let faces = match p.get_nonempty("faces") {
            Some(v) => Faces::parse(v).unwrap_or_else(|| {
                errors.push(format!("bad faces {v}"));
                Faces::ALL
            }),
            None => Faces::ALL,
        };

        let connect = match p.get_nonempty("connect") {
            Some("block") => Some(Connect::Block),
            Some("tile") => Some(Connect::Tile),
            Some("state") => Some(Connect::State),
            Some(other) => {
                errors.push(format!("bad connect {other}"));
                None
            }
            None => None,
        };

        let symmetry = match p.get_nonempty("symmetry") {
            None | Some("none") => Symmetry::None,
            Some("opposite") => Symmetry::Opposite,
            Some("all") => Symmetry::All,
            Some(other) => {
                errors.push(format!("bad symmetry {other}"));
                Symmetry::None
            }
        };

        let random_loops = match p.get_nonempty("randomLoops").map(str::parse::<u8>) {
            None => 0,
            Some(Ok(n)) if n <= 9 => n,
            Some(_) => {
                errors.push("randomLoops must be 0 to 9".into());
                0
            }
        };

        let mut compact_replacements = BTreeMap::new();
        for (k, v) in p.with_prefix("ctm.") {
            match (k.parse::<u8>(), v.trim().parse::<usize>()) {
                (Ok(case), Ok(tile)) if case <= 46 && tile < tiles.len() => {
                    compact_replacements.insert(case, tile);
                }
                _ => errors.push(format!("bad ctm.{k}={v}")),
            }
        }

        let list = |key: &str| -> Vec<String> {
            p.get(key).map(|v| split_list(v).map(str::to_owned).collect()).unwrap_or_default()
        };
        let connect_blocks = list("connectBlocks").iter().filter_map(|b| BlockMatcher::parse(b)).collect();
        let layer = match p.get_nonempty("layer") {
            Some("translucent") => Layer::Translucent,
            _ => Layer::Cutout,
        };

        let rule = CtmRule {
            path: path.to_owned(),
            method,
            tiles,
            match_tiles,
            match_blocks,
            weight: p.get_nonempty("weight").and_then(|v| v.parse().ok()).unwrap_or(0),
            connect,
            faces,
            biomes: list("biomes"),
            heights,
            inner_seams: p.get("innerSeams").and_then(parse_bool).unwrap_or(false),
            weights,
            random_loops,
            symmetry,
            linked: p.get("linked").and_then(parse_bool).unwrap_or(false),
            width,
            height,
            compact_replacements,
            connect_tiles: list("connectTiles"),
            connect_blocks,
            tint_index: p.get_nonempty("tintIndex").and_then(|v| v.parse().ok()).unwrap_or(-1),
            tint_block: p.get_nonempty("tintBlock").and_then(BlockMatcher::parse),
            layer,
            name: p.get_nonempty("name").map(str::to_owned),
        };
        if errors.is_empty() {
            Ok(rule)
        } else {
            Err(errors)
        }
    }

    /// Connect type in effect: the explicit one, else `block` for block rules and `tile`
    /// for tile rules.
    pub fn effective_connect(&self) -> Connect {
        self.connect.unwrap_or(if self.match_tiles.is_empty() { Connect::Block } else { Connect::Tile })
    }
}

/// What the renderer asks about.
pub struct Query<'a> {
    /// Texture of the face (e.g. `glass` or `minecraft:block/glass`).
    pub tile: Option<&'a str>,
    /// Block id (e.g. `minecraft:glass`).
    pub block: &'a str,
    /// Block state property lookup.
    pub state: &'a dyn Fn(&str) -> Option<String>,
    /// Face being drawn.
    pub face: Face,
    /// Biome id at the block.
    pub biome: Option<&'a str>,
    /// Block Y.
    pub y: i32,
}

fn tile_name_matches(pattern: &str, tile: &str) -> bool {
    let short = |s: &str| -> String {
        let s = s.strip_prefix("minecraft:").unwrap_or(s);
        let s = s.strip_prefix("block/").or_else(|| s.strip_prefix("textures/block/")).unwrap_or(s);
        s.strip_suffix(".png").unwrap_or(s).to_owned()
    };
    short(pattern) == short(tile)
}

fn passes_filters(rule: &CtmRule, q: &Query<'_>) -> bool {
    rule.faces.contains(q.face)
        && in_ranges(&rule.heights, q.y)
        && (rule.biomes.is_empty()
            || q.biome.is_some_and(|b| {
                let b = b.strip_prefix("minecraft:").unwrap_or(b);
                rule.biomes.iter().any(|x| x.strip_prefix("minecraft:").unwrap_or(x) == b)
            }))
}

/// Orders rules as OptiFine does among candidates: highest weight first, then file name.
pub fn sort_rules(rules: &mut [CtmRule]) {
    rules.sort_by(|a, b| b.weight.cmp(&a.weight).then_with(|| a.path.cmp(&b.path)));
}

/// Picks the rule for a face. Tile-based rules are checked before block-based ones; within
/// each group, the order of [`sort_rules`]. `rules` must already be sorted.
pub fn select<'r>(rules: &'r [CtmRule], q: &Query<'_>) -> Option<&'r CtmRule> {
    let by_tile = q.tile.and_then(|tile| {
        rules
            .iter()
            .filter(|r| r.match_tiles.iter().any(|t| tile_name_matches(t, tile)))
            .find(|r| passes_filters(r, q))
    });
    by_tile.or_else(|| {
        rules
            .iter()
            .filter(|r| r.match_blocks.iter().any(|b| b.matches(q.block, q.state)))
            .find(|r| passes_filters(r, q))
    })
}

/// Deterministic tile choice for `random` rules, honouring weights, `randomLoops` and
/// `symmetry`. The hash is this implementation's own: textures are stable per position
/// but not placed exactly where OptiFine would put them.
pub fn pick_random(rule: &CtmRule, x: i32, y: i32, z: i32, face: Face) -> usize {
    let n = rule.tiles.len().max(1);
    let face_key = match rule.symmetry {
        Symmetry::None => face as u64,
        Symmetry::Opposite => (face as u64).min(face.opposite() as u64),
        Symmetry::All => 0,
    };
    let mut h = (x as u32 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u32 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (z as u32 as u64).wrapping_mul(0x1656_67B1_9E37_79F9)
        ^ face_key.wrapping_mul(0x27D4_EB2F_1656_67C5);
    for _ in 0..=rule.random_loops {
        // splitmix64 finaliser
        h ^= h >> 30;
        h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h ^= h >> 27;
        h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
        h ^= h >> 31;
    }
    let total: u64 = rule.weights.iter().map(|w| u64::from(*w)).sum();
    if rule.weights.len() != n || total == 0 {
        return (h % n as u64) as usize;
    }
    let mut roll = h % total;
    for (i, w) in rule.weights.iter().enumerate() {
        let w = u64::from(*w);
        if roll < w {
            return i;
        }
        roll -= w;
    }
    n - 1
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn no_state(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn tiles_expand_like_the_docs() {
        let t = parse_tiles("0-2 name other.png <skip> <default> some/other/name.png", "optifine/ctm/x");
        assert_eq!(
            t,
            vec![
                Tile::Texture("optifine/ctm/x/0.png".into()),
                Tile::Texture("optifine/ctm/x/1.png".into()),
                Tile::Texture("optifine/ctm/x/2.png".into()),
                Tile::Texture("optifine/ctm/x/name.png".into()),
                Tile::Texture("optifine/ctm/x/other.png".into()),
                Tile::Skip,
                Tile::Default,
                Tile::Texture("some/other/name.png".into()),
            ]
        );
        assert_eq!(parse_tiles("glass-pane", "d"), vec![Tile::Texture("d/glass-pane.png".into())]);
    }

    #[test]
    fn block_matcher_formats() {
        let b = BlockMatcher::parse("minecraft:oak_stairs:facing=east,west:half=bottom").unwrap();
        assert_eq!(b.namespace, "minecraft");
        assert_eq!(b.name, "oak_stairs");
        assert_eq!(b.properties.len(), 2);
        let short = BlockMatcher::parse("oak_stairs:half=top").unwrap();
        assert_eq!((short.namespace.as_str(), short.name.as_str()), ("minecraft", "oak_stairs"));
        assert_eq!(BlockMatcher::parse("botania:blazeblock").unwrap().namespace, "botania");

        let state = |k: &str| match k {
            "facing" => Some("west".to_owned()),
            "half" => Some("bottom".to_owned()),
            _ => None,
        };
        assert!(b.matches("minecraft:oak_stairs", &state));
        assert!(b.matches("oak_stairs", &state));
        assert!(!b.matches("minecraft:birch_stairs", &state));
        assert!(!short.matches("oak_stairs", &state));
    }

    #[test]
    fn parses_a_full_rule() {
        let r = CtmRule::parse(
            "optifine/ctm/glass/glass.properties",
            "method=ctm\ntiles=0-46\nmatchBlocks=glass\nfaces=sides\nheights=(-64)-(-1) 100\nweight=5\ninnerSeams=true\n",
        )
        .unwrap();
        assert_eq!(r.method, Method::Ctm);
        assert_eq!(r.tiles.len(), 47);
        assert!(r.faces.contains(Face::North) && !r.faces.contains(Face::Top));
        assert_eq!(r.heights.len(), 2);
        assert_eq!(r.effective_connect(), Connect::Block);
        assert!(r.inner_seams);
    }

    #[test]
    fn infers_matches_from_file_name() {
        let r = CtmRule::parse("optifine/ctm/a/block_sandstone.properties", "method=top\ntiles=0\n").unwrap();
        assert_eq!(r.match_blocks[0].name, "sandstone");
        let r = CtmRule::parse("optifine/ctm/a/bookshelf.properties", "method=horizontal\ntiles=0-3\n").unwrap();
        assert_eq!(r.match_tiles, vec!["bookshelf".to_owned()]);
        assert_eq!(r.effective_connect(), Connect::Tile);
    }

    #[test]
    fn reports_problems() {
        let e = CtmRule::parse("x.properties", "method=ctm\ntiles=0-10\n").unwrap_err();
        assert!(e.iter().any(|m| m.contains("11 tiles")));
        let e = CtmRule::parse("x.properties", "method=wobble\n").unwrap_err();
        assert!(e.iter().any(|m| m.contains("unknown method")) && e.iter().any(|m| m.contains("missing tiles")));
        let e = CtmRule::parse("x.properties", "method=repeat\ntiles=0-3\n").unwrap_err();
        assert!(e.iter().any(|m| m.contains("width")));
        let e = CtmRule::parse("x.properties", "method=random\ntiles=0-2\nweights=1 2\n").unwrap_err();
        assert!(e.iter().any(|m| m.contains("weights")));
        let e = CtmRule::parse("x.properties", "method=overlay\ntiles=0-15 <default>\n").unwrap_err();
        assert!(e.iter().any(|m| m.contains("<default>")));
        let ok = CtmRule::parse("x.properties", "method=repeat\nwidth=2\nheight=2\ntiles=0-3\n");
        assert!(ok.is_ok());
        let compact = CtmRule::parse("x.properties", "method=ctm_compact\ntiles=0-6\nctm.46=5\nctm.17=6\n").unwrap();
        assert_eq!(compact.compact_replacements.get(&46), Some(&5));
    }

    #[test]
    fn selection_order() {
        let mut rules = vec![
            CtmRule::parse("optifine/ctm/b/block_glass.properties", "method=fixed\ntiles=0\n").unwrap(),
            CtmRule::parse("optifine/ctm/a/block_glass.properties", "method=fixed\ntiles=0\n").unwrap(),
            CtmRule::parse("optifine/ctm/c/block_glass.properties", "method=fixed\ntiles=0\nweight=3\nfaces=top\n")
                .unwrap(),
            CtmRule::parse("optifine/ctm/z/glass.properties", "method=fixed\ntiles=0\n").unwrap(),
        ];
        sort_rules(&mut rules);
        let q = |face, tile| Query { tile, block: "minecraft:glass", state: &no_state, face, biome: None, y: 64 };
        assert_eq!(select(&rules, &q(Face::Top, None)).unwrap().path, "optifine/ctm/c/block_glass.properties");
        assert_eq!(select(&rules, &q(Face::North, None)).unwrap().path, "optifine/ctm/a/block_glass.properties");
        assert_eq!(
            select(&rules, &q(Face::North, Some("minecraft:block/glass"))).unwrap().path,
            "optifine/ctm/z/glass.properties",
            "tile rules first"
        );
    }

    #[test]
    fn random_is_stable_weighted_and_symmetric() {
        let r = CtmRule::parse("x.properties", "method=random\ntiles=0-1\nweights=0 1\nsymmetry=opposite\n").unwrap();
        for i in 0..50 {
            assert_eq!(pick_random(&r, i, 3, -i, Face::North), 1, "weight 0 never chosen");
        }
        let r = CtmRule::parse("x.properties", "method=random\ntiles=0-7\nsymmetry=opposite\n").unwrap();
        for i in 0..50 {
            assert_eq!(pick_random(&r, i, 1, 2, Face::North), pick_random(&r, i, 1, 2, Face::South));
            assert_eq!(pick_random(&r, i, 1, 2, Face::East), pick_random(&r, i, 1, 2, Face::East));
        }
        let mut seen = [false; 8];
        for i in 0..400 {
            seen[pick_random(&r, i, 0, i * 7, Face::Top)] = true;
        }
        assert!(seen.iter().all(|s| *s), "every tile gets used");
    }
}
