//! Hunger maths for an AppleSkin-like HUD.
//!
//! Reproduces the vanilla food rules (food level 0–20, saturation capped by the food level,
//! exhaustion consumed 4 points at a time, natural regeneration) so the HUD can show:
//! * what eating the held food would give ([`FoodState::after_eating`]);
//! * the saturation and exhaustion overlays ([`hunger_icons`], [`exhaustion_fraction`]);
//! * how much health that food would end up restoring ([`estimate_health_gain`]).
//!
//! Everything is allocation-free so it can run every frame.

/// Highest food level.
pub const MAX_FOOD: i32 = 20;
/// Highest exhaustion value.
pub const MAX_EXHAUSTION: f32 = 40.0;
/// Exhaustion consumed per step (one saturation point or one food point).
pub const EXHAUSTION_PER_POINT: f32 = 4.0;
/// Number of hunger icons in the HUD.
pub const ICONS: usize = 10;

/// Game difficulty, as far as hunger is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Difficulty {
    /// No hunger loss from exhaustion, no starvation damage.
    Peaceful,
    /// Starvation stops at 10 health.
    Easy,
    /// Starvation stops at 1 health.
    #[default]
    Normal,
    /// Starvation can kill.
    Hard,
}

/// What a food item gives (the `nutrition` and `saturation` of its food component).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FoodValues {
    /// Food points restored.
    pub nutrition: i32,
    /// Saturation points restored (already `nutrition × modifier × 2`).
    pub saturation: f32,
}

impl FoodValues {
    /// Builds the values from nutrition and the legacy saturation modifier.
    pub fn from_modifier(nutrition: i32, modifier: f32) -> Self {
        FoodValues { nutrition, saturation: nutrition as f32 * modifier * 2.0 }
    }
}

/// A player's hunger state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoodState {
    /// Food level, 0 to 20.
    pub food: i32,
    /// Saturation, 0 to `food`.
    pub saturation: f32,
    /// Exhaustion, 0 to 40.
    pub exhaustion: f32,
}

impl Default for FoodState {
    fn default() -> Self {
        // A freshly spawned player.
        FoodState { food: MAX_FOOD, saturation: 5.0, exhaustion: 0.0 }
    }
}

impl FoodState {
    /// The state after eating `food`, following the vanilla rule: food level capped at 20,
    /// then saturation capped by the new food level.
    pub fn after_eating(self, food: FoodValues) -> FoodState {
        let new_food = (self.food + food.nutrition).clamp(0, MAX_FOOD);
        let new_sat = (self.saturation + food.saturation).clamp(0.0, new_food as f32);
        FoodState { food: new_food, saturation: new_sat, exhaustion: self.exhaustion }
    }

    /// Adds exhaustion (capped at 40), as running, jumping or fighting do.
    pub fn add_exhaustion(&mut self, amount: f32) {
        self.exhaustion = (self.exhaustion + amount).min(MAX_EXHAUSTION);
    }

    /// Consumes exhaustion the way one game tick does: if it exceeds 4, remove 4 and take
    /// one point of saturation, or of food if there is no saturation left (not in peaceful).
    pub fn consume_exhaustion(&mut self, difficulty: Difficulty) {
        if self.exhaustion > EXHAUSTION_PER_POINT {
            self.exhaustion -= EXHAUSTION_PER_POINT;
            if self.saturation > 0.0 {
                self.saturation = (self.saturation - 1.0).max(0.0);
            } else if difficulty != Difficulty::Peaceful {
                self.food = (self.food - 1).max(0);
            }
        }
    }
}

/// Fill of one hunger icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fill {
    /// Empty.
    #[default]
    Empty,
    /// Half.
    Half,
    /// Full.
    Full,
}

impl Fill {
    fn of(points: i32, index: usize) -> Fill {
        let base = index as i32 * 2;
        if points >= base + 2 {
            Fill::Full
        } else if points == base + 1 {
            Fill::Half
        } else {
            Fill::Empty
        }
    }
}

/// What to draw for one hunger icon (index 0 is the rightmost icon in vanilla's layout).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HungerIcon {
    /// Current food.
    pub food: Fill,
    /// Food after eating the held item (draw it flashing when it differs from `food`).
    pub preview: Fill,
    /// Saturation overlay, 0.0 to 1.0 in quarters.
    pub saturation: f32,
    /// Saturation overlay after eating, 0.0 to 1.0 in quarters.
    pub saturation_preview: f32,
}

fn saturation_fill(saturation: f32, index: usize) -> f32 {
    let part = (saturation - index as f32 * 2.0).clamp(0.0, 2.0) / 2.0;
    // Four steps per icon, like the saturation sprites.
    (part * 4.0).floor() / 4.0
}

/// The ten hunger icons for the current state and, if the player holds food, the preview.
pub fn hunger_icons(now: FoodState, held: Option<FoodValues>) -> [HungerIcon; ICONS] {
    let after = held.map_or(now, |f| now.after_eating(f));
    let mut icons = [HungerIcon::default(); ICONS];
    for (i, icon) in icons.iter_mut().enumerate() {
        *icon = HungerIcon {
            food: Fill::of(now.food, i),
            preview: Fill::of(after.food, i),
            saturation: saturation_fill(now.saturation, i),
            saturation_preview: saturation_fill(after.saturation, i),
        };
    }
    icons
}

/// Part of the hunger bar the exhaustion underlay covers, 0.0 to 1.0
/// (1.0 = the next point of saturation or food is about to go).
pub fn exhaustion_fraction(state: FoodState) -> f32 {
    (state.exhaustion / EXHAUSTION_PER_POINT).clamp(0.0, 1.0)
}

/// Alpha for flashing preview icons, between `min` and 1.0, from a time in ticks
/// (pass `ticks + partial_tick`). One pulse lasts `period` ticks.
pub fn flash_alpha(time_ticks: f32, period: f32, min: f32) -> f32 {
    let period = if period > 0.0 { period } else { 20.0 };
    let phase = (time_ticks / period).fract();
    let wave = 0.5 - 0.5 * (phase * std::f32::consts::TAU).cos();
    min + (1.0 - min) * wave
}

/// Tooltip line values: hunger shanks (in half shanks) and saturation icons.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TooltipValues {
    /// Full shanks.
    pub full_shanks: i32,
    /// A half shank at the end.
    pub half_shank: bool,
    /// Saturation, in points.
    pub saturation: f32,
}

/// What the tooltip shows for a food.
pub fn tooltip_values(food: FoodValues) -> TooltipValues {
    let n = food.nutrition.max(0);
    TooltipValues { full_shanks: n / 2, half_shank: n % 2 == 1, saturation: food.saturation.max(0.0) }
}

/// Settings for [`estimate_health_gain`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegenContext {
    /// Current health.
    pub health: f32,
    /// Maximum health.
    pub max_health: f32,
    /// `naturalRegeneration` game rule.
    pub natural_regeneration: bool,
    /// Difficulty.
    pub difficulty: Difficulty,
}

/// Simulates natural regeneration tick by tick from `state` (typically
/// [`FoodState::after_eating`]) and returns the health it would restore, assuming the player
/// does nothing else. Vanilla rules:
/// * food 20 with saturation: every 10 ticks heal `min(sat, 6) / 6` and add `min(sat, 6)` exhaustion;
/// * food 18 or more: every 80 ticks heal 1 and add 6 exhaustion;
/// * exhaustion above 4 consumes saturation, then food.
///
/// Stops when healing stops or after `max_ticks`.
pub fn estimate_health_gain(state: FoodState, ctx: RegenContext, max_ticks: u32) -> f32 {
    if !ctx.natural_regeneration {
        return 0.0;
    }
    let mut s = state;
    let mut health = ctx.health.min(ctx.max_health);
    let mut timer = 0u32;
    for _ in 0..max_ticks {
        if health >= ctx.max_health {
            break;
        }
        s.consume_exhaustion(ctx.difficulty);
        let hurt = health < ctx.max_health;
        if s.saturation > 0.0 && hurt && s.food >= MAX_FOOD {
            timer += 1;
            if timer >= 10 {
                let used = s.saturation.min(6.0);
                health = (health + used / 6.0).min(ctx.max_health);
                s.add_exhaustion(used);
                timer = 0;
            }
        } else if s.food >= 18 && hurt {
            timer += 1;
            if timer >= 80 {
                health = (health + 1.0).min(ctx.max_health);
                s.add_exhaustion(6.0);
                timer = 0;
            }
        } else {
            break;
        }
    }
    health - ctx.health.min(ctx.max_health)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn eating_caps_food_then_saturation() {
        let s = FoodState { food: 14, saturation: 2.0, exhaustion: 0.0 };
        // Steak: nutrition 8, modifier 0.8 → saturation 12.8.
        let steak = FoodValues::from_modifier(8, 0.8);
        assert!(near(steak.saturation, 12.8));
        let after = s.after_eating(steak);
        assert_eq!(after.food, 20);
        assert!(near(after.saturation, 14.8));

        let full = FoodState { food: 20, saturation: 18.0, exhaustion: 0.0 };
        assert!(near(full.after_eating(steak).saturation, 20.0), "saturation capped by food level");
        let hungry = FoodState { food: 2, saturation: 0.0, exhaustion: 0.0 };
        let cookie = FoodValues::from_modifier(2, 0.1);
        let a = hungry.after_eating(cookie);
        assert_eq!(a.food, 4);
        assert!(near(a.saturation, 0.4));
    }

    #[test]
    fn exhaustion_eats_saturation_then_food() {
        let mut s = FoodState { food: 10, saturation: 0.5, exhaustion: 4.5 };
        s.consume_exhaustion(Difficulty::Normal);
        assert!(near(s.exhaustion, 0.5));
        assert!(near(s.saturation, 0.0));
        assert_eq!(s.food, 10);
        s.add_exhaustion(4.0);
        s.consume_exhaustion(Difficulty::Normal);
        assert_eq!(s.food, 9);
        s.add_exhaustion(100.0);
        assert!(near(s.exhaustion, 40.0));
        let mut p = FoodState { food: 10, saturation: 0.0, exhaustion: 5.0 };
        p.consume_exhaustion(Difficulty::Peaceful);
        assert_eq!(p.food, 10, "no food loss in peaceful");
    }

    #[test]
    fn icons_and_preview() {
        let now = FoodState { food: 7, saturation: 3.0, exhaustion: 2.0 };
        let icons = hunger_icons(now, Some(FoodValues { nutrition: 4, saturation: 2.0 }));
        assert_eq!(icons[0].food, Fill::Full);
        assert_eq!(icons[3].food, Fill::Half);
        assert_eq!(icons[4].food, Fill::Empty);
        assert_eq!(icons[5].preview, Fill::Half, "11 food after eating");
        assert!(near(icons[0].saturation, 1.0));
        assert!(near(icons[1].saturation, 0.5));
        assert!(near(icons[2].saturation, 0.0));
        assert!(near(icons[2].saturation_preview, 0.5), "5 saturation after eating");
        assert!(near(exhaustion_fraction(now), 0.5));
        let no_food = hunger_icons(now, None);
        assert!(no_food.iter().all(|i| i.food == i.preview));
    }

    #[test]
    fn tooltip_and_flash() {
        let t = tooltip_values(FoodValues { nutrition: 5, saturation: 6.0 });
        assert_eq!((t.full_shanks, t.half_shank), (2, true));
        assert!(near(flash_alpha(0.0, 20.0, 0.2), 0.2));
        assert!(near(flash_alpha(10.0, 20.0, 0.2), 1.0));
    }

    #[test]
    fn health_estimate() {
        let ctx = RegenContext { health: 10.0, max_health: 20.0, natural_regeneration: true, difficulty: Difficulty::Normal };
        // Full food, plenty of saturation: heals to full.
        let s = FoodState { food: 20, saturation: 20.0, exhaustion: 0.0 };
        assert!(near(estimate_health_gain(s, ctx, 100_000), 10.0));
        // Food 17 and no saturation: no regeneration at all.
        let s = FoodState { food: 17, saturation: 0.0, exhaustion: 0.0 };
        assert!(near(estimate_health_gain(s, ctx, 100_000), 0.0));
        // Food 18, no saturation: 1 HP per 80 ticks until exhaustion drops food below 18.
        let s = FoodState { food: 18, saturation: 0.0, exhaustion: 0.0 };
        let gain = estimate_health_gain(s, ctx, 100_000);
        assert!((1.0..10.0).contains(&gain), "gain {gain}");
        let off = RegenContext { natural_regeneration: false, ..ctx };
        assert!(near(estimate_health_gain(s, off, 100_000), 0.0));
    }
}
