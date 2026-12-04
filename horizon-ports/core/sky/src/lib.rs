//! OptiFine custom skies: `optifine/sky/world<N>/sky<M>.properties`.
//!
//! Implements the format described in `OptiFineDoc/doc/sky.properties`: texture path
//! resolution, fade times, blend modes, rotation, days, weather, biomes, heights and the
//! smoothing transition. Drawing the skybox is left to the mod, which gets from here which
//! layers are active, how bright they are and how much they are rotated.
//!
//! Skyboxify is GPL-3.0; this is an independent implementation from the format docs.
//! The FabricSkyboxes JSON format is not covered.

use hp_props::{in_ranges, parse_bool, parse_ranges, split_list, IntRange, Properties};

/// Ticks in a Minecraft day.
pub const DAY_TICKS: f32 = 24_000.0;

/// A texture location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TexturePath {
    /// Namespace.
    pub namespace: String,
    /// Path inside `assets/<namespace>/`.
    pub path: String,
}

/// Resolves a texture reference written in a sky properties file, following the docs:
/// * `path/file` → `assets/minecraft/path/file`;
/// * `~/path/file` → `assets/minecraft/optifine/path/file`;
/// * `./path/file` → next to the properties file;
/// * `namespace:path/file` → `assets/namespace/path/file`.
///
/// `properties_dir` is the folder of the properties file inside `assets/minecraft`.
pub fn resolve_texture(reference: &str, properties_dir: &str) -> TexturePath {
    let r = reference.trim();
    let mc = |path: String| TexturePath { namespace: "minecraft".into(), path };
    if let Some(rest) = r.strip_prefix("~/") {
        mc(format!("optifine/{rest}"))
    } else if let Some(rest) = r.strip_prefix("./") {
        mc(if properties_dir.is_empty() { rest.to_owned() } else { format!("{properties_dir}/{rest}") })
    } else if let Some((ns, path)) = r.split_once(':') {
        TexturePath { namespace: ns.to_owned(), path: path.to_owned() }
    } else {
        mc(r.to_owned())
    }
}

/// Converts `hh:mm` (24-hour clock) to day ticks: 6:00 is tick 0, 12:00 is 6000,
/// 18:00 is 12000, 0:00 is 18000.
pub fn parse_time(hhmm: &str) -> Option<f32> {
    let (h, m) = hhmm.trim().split_once(':')?;
    let h: u32 = h.trim().parse().ok()?;
    let m: u32 = m.trim().parse().ok()?;
    if h > 23 || m > 59 {
        return None;
    }
    let minutes = (h * 60 + m) as f32;
    Some((minutes * 1000.0 / 60.0 - 6000.0).rem_euclid(DAY_TICKS))
}

fn wrap(t: f32) -> f32 {
    t.rem_euclid(DAY_TICKS)
}

/// Fade times, in day ticks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fade {
    /// Brightness starts rising.
    pub start_in: f32,
    /// Brightness reaches 1.
    pub end_in: f32,
    /// Brightness starts falling (derived: `end_out − (end_in − start_in)`).
    pub start_out: f32,
    /// Brightness reaches 0.
    pub end_out: f32,
}

impl Fade {
    /// Builds fade times from the three documented properties.
    pub fn new(start_in: f32, end_in: f32, end_out: f32) -> Self {
        let fade_len = wrap(end_in - start_in);
        Fade { start_in, end_in, start_out: wrap(end_out - fade_len), end_out }
    }

    /// Brightness, 0.0 to 1.0, at a time of day in ticks (wraps around midnight).
    pub fn brightness(&self, time_of_day: f32) -> f32 {
        let x = wrap(time_of_day - self.start_in);
        let len_in = wrap(self.end_in - self.start_in);
        let to_start_out = wrap(self.start_out - self.start_in);
        let to_end_out = wrap(self.end_out - self.start_in);
        if x < len_in {
            x / len_in
        } else if x < to_start_out {
            1.0
        } else if x < to_end_out {
            let len_out = to_end_out - to_start_out;
            if len_out <= 0.0 {
                0.0
            } else {
                1.0 - (x - to_start_out) / len_out
            }
        } else {
            0.0
        }
    }
}

/// How a layer is combined with what is below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Blend {
    /// Add (default).
    #[default]
    Add,
    /// Subtract.
    Subtract,
    /// Multiply.
    Multiply,
    /// Dodge.
    Dodge,
    /// Burn.
    Burn,
    /// Screen.
    Screen,
    /// Replace, without gradual fading.
    Replace,
    /// Overlay.
    Overlay,
    /// Weighted by alpha.
    Alpha,
}

impl Blend {
    /// Parses the `blend` value.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim() {
            "add" => Blend::Add,
            "subtract" => Blend::Subtract,
            "multiply" => Blend::Multiply,
            "dodge" => Blend::Dodge,
            "burn" => Blend::Burn,
            "screen" => Blend::Screen,
            "replace" => Blend::Replace,
            "overlay" => Blend::Overlay,
            "alpha" => Blend::Alpha,
            _ => return None,
        })
    }
}

/// Weather conditions, as a bit set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Weathers(u8);

/// Current weather.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weather {
    /// Clear.
    Clear,
    /// Rain.
    Rain,
    /// Thunderstorm.
    Thunder,
}

impl Weathers {
    /// Default: clear only.
    pub const CLEAR: Weathers = Weathers(1);

    /// Parses `weather=clear rain thunder`.
    pub fn parse(value: &str) -> Option<Self> {
        let mut bits = 0;
        for w in split_list(value) {
            bits |= match w {
                "clear" => 1,
                "rain" => 2,
                "thunder" => 4,
                _ => return None,
            };
        }
        Some(Weathers(bits))
    }

    /// True if the layer shows in this weather.
    pub fn contains(self, w: Weather) -> bool {
        let bit = match w {
            Weather::Clear => 1,
            Weather::Rain => 2,
            Weather::Thunder => 4,
        };
        self.0 & bit != 0
    }
}

/// Which file a sky properties path is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerKind {
    /// `sky<N>.properties`, drawn in increasing `N`.
    Sky(u32),
    /// `sun.properties`.
    Sun,
    /// `moon_phases.properties`.
    MoonPhases,
}

/// Parses `optifine/sky/world<W>/<file>.properties` into the world number and the kind of
/// layer. World 0 is the overworld, world 1 the End.
pub fn parse_layer_path(path: &str) -> Option<(u32, LayerKind)> {
    let rest = path.strip_prefix("optifine/sky/world")?;
    let (world, file) = rest.split_once('/')?;
    let world: u32 = world.parse().ok()?;
    let stem = file.strip_suffix(".properties")?;
    let kind = match stem {
        "sun" => LayerKind::Sun,
        "moon_phases" => LayerKind::MoonPhases,
        s => LayerKind::Sky(s.strip_prefix("sky")?.parse().ok()?),
    };
    Some((world, kind))
}

/// One sky layer.
#[derive(Debug, Clone, PartialEq)]
pub struct SkyLayer {
    /// Path of the properties file inside `assets/minecraft`.
    pub path: String,
    /// Texture.
    pub source: TexturePath,
    /// Fade times (`None` = always fully visible).
    pub fade: Option<Fade>,
    /// Blend mode.
    pub blend: Blend,
    /// Turns with the time of day.
    pub rotate: bool,
    /// Rotation speed (turns per day).
    pub speed: f32,
    /// Rotation axis, normalised.
    pub axis: [f32; 3],
    /// Days of the loop when the layer shows (empty = every day).
    pub days: Vec<IntRange>,
    /// Days in the loop (default 8).
    pub days_loop: u32,
    /// Weather.
    pub weather: Weathers,
    /// Biomes (empty = all).
    pub biomes: Vec<String>,
    /// Heights (empty = all).
    pub heights: Vec<IntRange>,
    /// Brightness smoothing time, in seconds (default 1).
    pub transition: f32,
}

/// Current conditions.
#[derive(Debug, Clone, Copy)]
pub struct SkyContext<'a> {
    /// Time of day in ticks (`dayTime % 24000`).
    pub time_of_day: f32,
    /// Total world time in ticks, to count days.
    pub world_time: i64,
    /// Weather.
    pub weather: Weather,
    /// Biome at the camera.
    pub biome: Option<&'a str>,
    /// Camera block Y.
    pub y: i32,
}

impl SkyLayer {
    /// Parses a properties file. `path` is relative to `assets/minecraft`.
    pub fn parse(path: &str, text: &str) -> Result<Self, Vec<String>> {
        let p = Properties::parse(text);
        let mut errors = Vec::new();
        let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
        let stem = file.strip_suffix(".properties").unwrap_or(file);

        let source = match p.get_nonempty("source") {
            Some(s) => resolve_texture(s, dir),
            None => resolve_texture(&format!("./{stem}.png"), dir),
        };

        let time = |key: &str, errors: &mut Vec<String>| -> Option<f32> {
            let v = p.get_nonempty(key)?;
            let t = parse_time(v);
            if t.is_none() {
                errors.push(format!("bad time {key}={v}"));
            }
            t
        };
        let start_in = time("startFadeIn", &mut errors);
        let end_in = time("endFadeIn", &mut errors);
        let end_out = time("endFadeOut", &mut errors);
        let fade = match (start_in, end_in, end_out) {
            (Some(a), Some(b), Some(c)) => Some(Fade::new(a, b, c)),
            (None, None, None) => None,
            _ => {
                errors.push("startFadeIn, endFadeIn and endFadeOut go together".into());
                None
            }
        };

        let blend = match p.get_nonempty("blend") {
            Some(b) => Blend::parse(b).unwrap_or_else(|| {
                errors.push(format!("bad blend {b}"));
                Blend::Add
            }),
            None => Blend::Add,
        };

        let speed = match p.get_nonempty("speed") {
            Some(s) => s.parse::<f32>().ok().filter(|v| v.is_finite()).unwrap_or_else(|| {
                errors.push(format!("bad speed {s}"));
                1.0
            }),
            None => 1.0,
        };

        let axis = match p.get_nonempty("axis") {
            Some(a) => {
                let v: Vec<f32> = split_list(a).filter_map(|x| x.parse().ok()).collect();
                let len = v.iter().map(|x| x * x).sum::<f32>().sqrt();
                if v.len() == 3 && len > 0.0 && len.is_finite() {
                    [v[0] / len, v[1] / len, v[2] / len]
                } else {
                    errors.push(format!("bad axis {a}"));
                    [0.0, 0.0, 1.0]
                }
            }
            None => [0.0, 0.0, 1.0],
        };

        let ranges = |key: &str, errors: &mut Vec<String>| -> Vec<IntRange> {
            p.get_nonempty(key)
                .map(|v| {
                    parse_ranges(v).unwrap_or_else(|e| {
                        errors.push(e);
                        Vec::new()
                    })
                })
                .unwrap_or_default()
        };
        let days = ranges("days", &mut errors);
        let heights = ranges("heights", &mut errors);
        let days_loop = match p.get_nonempty("daysLoop") {
            Some(v) => v.parse::<u32>().ok().filter(|n| *n > 0).unwrap_or_else(|| {
                errors.push(format!("bad daysLoop {v}"));
                8
            }),
            None => 8,
        };

        let weather = match p.get_nonempty("weather") {
            Some(w) => Weathers::parse(w).unwrap_or_else(|| {
                errors.push(format!("bad weather {w}"));
                Weathers::CLEAR
            }),
            None => Weathers::CLEAR,
        };

        let layer = SkyLayer {
            path: path.to_owned(),
            source,
            fade,
            blend,
            rotate: p.get("rotate").and_then(parse_bool).unwrap_or(true),
            speed,
            axis,
            days,
            days_loop,
            weather,
            biomes: p.get("biomes").map(|v| split_list(v).map(str::to_owned).collect()).unwrap_or_default(),
            heights,
            transition: p.get_nonempty("transition").and_then(|v| v.parse().ok()).filter(|t: &f32| *t >= 0.0).unwrap_or(1.0),
        };
        if errors.is_empty() {
            Ok(layer)
        } else {
            Err(errors)
        }
    }

    /// Day number inside the loop. Days are counted from world time 0 in steps of 24000
    /// ticks (to be checked against OptiFine's own day counting).
    pub fn day_in_loop(&self, world_time: i64) -> u32 {
        (world_time.div_euclid(DAY_TICKS as i64)).rem_euclid(i64::from(self.days_loop)) as u32
    }

    /// True if the conditions (days, weather, biome, height) allow the layer.
    pub fn conditions_met(&self, ctx: &SkyContext<'_>) -> bool {
        let day_ok = self.days.is_empty() || in_ranges(&self.days, self.day_in_loop(ctx.world_time) as i32);
        let biome_ok = self.biomes.is_empty()
            || ctx.biome.is_some_and(|b| {
                let b = b.strip_prefix("minecraft:").unwrap_or(b);
                self.biomes.iter().any(|x| x.strip_prefix("minecraft:").unwrap_or(x) == b)
            });
        day_ok && biome_ok && self.weather.contains(ctx.weather) && in_ranges(&self.heights, ctx.y)
    }

    /// Target brightness, before smoothing: 0 if conditions fail, else the fade value.
    /// With [`Blend::Replace`] any brightness above 0 counts as full.
    pub fn target_brightness(&self, ctx: &SkyContext<'_>) -> f32 {
        if !self.conditions_met(ctx) {
            return 0.0;
        }
        let b = self.fade.map_or(1.0, |f| f.brightness(ctx.time_of_day));
        if self.blend == Blend::Replace && b > 0.0 {
            1.0
        } else {
            b
        }
    }

    /// Rotation angle in degrees, from the celestial angle (0.0 to 1.0) the game uses for
    /// the sun. Zero when `rotate=false`.
    pub fn rotation_degrees(&self, celestial_angle: f32) -> f32 {
        if self.rotate {
            (celestial_angle * 360.0 * self.speed).rem_euclid(360.0)
        } else {
            0.0
        }
    }
}

/// Smooths brightness changes over the layer's transition time.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Smoothed {
    /// Current value.
    pub value: f32,
    initialised: bool,
}

impl Smoothed {
    /// Moves toward `target` by at most `dt / transition` (`dt` in seconds). The first call
    /// jumps straight to the target.
    pub fn update(&mut self, target: f32, dt: f32, transition: f32) -> f32 {
        if !self.initialised || transition <= 0.0 {
            self.value = target;
            self.initialised = true;
            return self.value;
        }
        let step = (dt / transition).max(0.0);
        let diff = target - self.value;
        self.value += diff.clamp(-step, step);
        self.value
    }
}

/// Sorts layers of one world in drawing order (`sky0`, `sky1`, …).
pub fn sort_layers(layers: &mut [SkyLayer]) {
    layers.sort_by_key(|l| match parse_layer_path(&l.path) {
        Some((_, LayerKind::Sky(n))) => n,
        _ => u32::MAX,
    });
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    fn ctx(time_of_day: f32) -> SkyContext<'static> {
        SkyContext { time_of_day, world_time: 0, weather: Weather::Clear, biome: None, y: 64 }
    }

    #[test]
    fn times_match_the_documented_reference_points() {
        assert!(near(parse_time("6:00").unwrap(), 0.0));
        assert!(near(parse_time("12:00").unwrap(), 6000.0));
        assert!(near(parse_time("18:00").unwrap(), 12000.0));
        assert!(near(parse_time("0:00").unwrap(), 18000.0));
        assert!(parse_time("25:00").is_none());
    }

    #[test]
    fn fade_curve() {
        // Night sky: fades in 18:00-19:00, fully visible, fades out to 6:00.
        let f = Fade::new(parse_time("18:00").unwrap(), parse_time("19:00").unwrap(), parse_time("6:00").unwrap());
        assert!(near(f.start_out, parse_time("5:00").unwrap()), "start_out derived");
        assert!(near(f.brightness(parse_time("12:00").unwrap()), 0.0));
        assert!(near(f.brightness(parse_time("18:30").unwrap()), 0.5));
        assert!(near(f.brightness(parse_time("0:00").unwrap()), 1.0));
        assert!(near(f.brightness(parse_time("5:30").unwrap()), 0.5));
        assert!(near(f.brightness(parse_time("6:00").unwrap()), 0.0));
    }

    #[test]
    fn parses_layer_and_paths() {
        let l = SkyLayer::parse(
            "optifine/sky/world0/sky1.properties",
            "startFadeIn=18:00\nendFadeIn=19:00\nendFadeOut=6:00\nblend=replace\nspeed=0.5\naxis=0 0 -2\ndays=0 2-4\ndaysLoop=7\nweather=clear rain\nbiomes=plains minecraft:desert\nheights=(-64)-0\ntransition=3\n",
        )
        .unwrap();
        assert_eq!(l.source, TexturePath { namespace: "minecraft".into(), path: "optifine/sky/world0/sky1.png".into() });
        assert_eq!(l.axis, [0.0, 0.0, -1.0]);
        assert_eq!(l.days_loop, 7);
        assert!(l.weather.contains(Weather::Rain) && !l.weather.contains(Weather::Thunder));
        assert!(near(l.transition, 3.0));
        assert_eq!(parse_layer_path(&l.path), Some((0, LayerKind::Sky(1))));
        assert_eq!(parse_layer_path("optifine/sky/world1/moon_phases.properties"), Some((1, LayerKind::MoonPhases)));

        assert_eq!(resolve_texture("~/sky/stars.png", "x").path, "optifine/sky/stars.png");
        assert_eq!(resolve_texture("mypack:sky/a.png", "x").namespace, "mypack");
        assert_eq!(resolve_texture("textures/sky.png", "x").path, "textures/sky.png");
    }

    #[test]
    fn conditions_and_replace_blend() {
        let l = SkyLayer::parse(
            "optifine/sky/world0/sky0.properties",
            "startFadeIn=18:00\nendFadeIn=19:00\nendFadeOut=6:00\nblend=replace\ndays=1\nbiomes=desert\nheights=0-100\n",
        )
        .unwrap();
        let mut c = SkyContext { world_time: 24_000, biome: Some("minecraft:desert"), ..ctx(parse_time("18:06").unwrap()) };
        assert!(near(l.target_brightness(&c), 1.0), "replace jumps to full");
        c.world_time = 0;
        assert!(near(l.target_brightness(&c), 0.0), "wrong day");
        c.world_time = 24_000 * 9;
        assert!(near(l.target_brightness(&c), 1.0), "day 9 mod 8 = 1");
        c.weather = Weather::Rain;
        assert!(near(l.target_brightness(&c), 0.0), "clear only by default");
        c.weather = Weather::Clear;
        c.biome = Some("minecraft:plains");
        assert!(near(l.target_brightness(&c), 0.0));
    }

    #[test]
    fn defaults_rotation_and_errors() {
        let l = SkyLayer::parse("optifine/sky/world0/sky0.properties", "").unwrap();
        assert!(l.fade.is_none() && l.rotate && l.blend == Blend::Add);
        assert!(near(l.target_brightness(&ctx(0.0)), 1.0));
        assert!(near(l.rotation_degrees(0.25), 90.0));
        let still = SkyLayer::parse("optifine/sky/world0/sky0.properties", "rotate=false").unwrap();
        assert!(near(still.rotation_degrees(0.25), 0.0));

        let e = SkyLayer::parse("p/sky0.properties", "startFadeIn=18:00\naxis=0 0 0\nblend=glow\n").unwrap_err();
        assert_eq!(e.len(), 3);
    }

    #[test]
    fn smoothing_and_sorting() {
        let mut s = Smoothed::default();
        assert!(near(s.update(1.0, 0.1, 1.0), 1.0), "first value jumps");
        assert!(near(s.update(0.0, 0.25, 1.0), 0.75));
        assert!(near(s.update(0.0, 10.0, 1.0), 0.0));

        let mut layers: Vec<SkyLayer> = ["sky10", "sky2", "sky0"]
            .iter()
            .map(|n| SkyLayer::parse(&format!("optifine/sky/world0/{n}.properties"), "").unwrap())
            .collect();
        sort_layers(&mut layers);
        let order: Vec<_> = layers.iter().map(|l| l.path.rsplit('/').next().unwrap().to_owned()).collect();
        assert_eq!(order, vec!["sky0.properties", "sky2.properties", "sky10.properties"]);
    }
}
