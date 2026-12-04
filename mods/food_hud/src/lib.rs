//! Food HUD: an AppleSkin-like hunger display for Horizon.
//!
//! * Holding food: the hunger icons it would fill flash on the food bar.
//! * Saturation is drawn as a golden outline over the hunger icons (also after eating).
//! * Exhaustion is a thin bar above the food row (the client only knows it in single player).
//! * Food tooltips get a line with the hunger and saturation they restore.
//!
//! Nothing is drawn when vanilla hides the food row: in creative and spectator mode, under F1,
//! and on a ridden animal whose hearts replace the food row.
//!
//! Client-side only: nothing is sent to the server, so it works on any server.
//! The maths live in the `hp-food` core crate (core/food).

use hp_food::{exhaustion_fraction, flash_alpha, hunger_icons, tooltip_values, Fill, FoodState, FoodValues, ICONS};
use std::sync::atomic::{AtomicBool, Ordering};

use mod_api::{
    self, ClientHost, GuiDraw, GuiLayer, GuiLayerDrawEvent, GuiLayerPlacement, Hand, HealthHudEvent, Hooks,
    ItemKey, ItemStack, ItemTooltipEvent, LivingRef, RegisterGuiLayersEvent, RegistrationContext, Tag, Text,
};

const LAYER: &str = "food_hud:overlay";
const FOOD_COMPONENT: &str = "minecraft:food";

/// Size of one hunger icon and the step between icons, in GUI pixels (vanilla's layout).
const ICON: f32 = 9.0;
const STEP: f32 = 8.0;

/// Edge pixels of the hunger icon's silhouette, as `(row, first column, length)` runs in its
/// 9x9 grid. Painted gold, they turn the icon's dark outline into the saturation outline.
const OUTLINE: [(u8, u8, u8); 16] = [
    (0, 2, 2),
    (1, 1, 1),
    (1, 4, 1),
    (2, 0, 1),
    (2, 5, 1),
    (3, 0, 1),
    (3, 6, 1),
    (4, 1, 1),
    (4, 6, 1),
    (5, 2, 1),
    (5, 6, 1),
    (6, 3, 3),
    (6, 7, 2),
    (7, 6, 1),
    (7, 8, 1),
    (8, 6, 2),
];

const SATURATION_GOLD: u32 = 0xFFFF_D700;

struct Mod {
    /// Start of the mod's own clock, for the flashing preview.
    started: std::time::Instant,
    /// Set when vanilla laid out the health and food rows: it does not in creative or spectator
    /// mode, nor under F1.
    food_row_shown: AtomicBool,
    /// The food row is drawn with the Hunger effect's icons.
    hunger_effect: AtomicBool,
}

impl Default for Mod {
    fn default() -> Self {
        Mod {
            started: std::time::Instant::now(),
            food_row_shown: AtomicBool::new(false),
            hunger_effect: AtomicBool::new(false),
        }
    }
}

/// `nutrition` and `saturation` of a `minecraft:food` component value.
fn food_from_tag(tag: &Tag) -> Option<FoodValues> {
    let nutrition = match tag.get("nutrition")? {
        Tag::Int(n) => *n,
        Tag::Short(n) => i32::from(*n),
        Tag::Byte(n) => i32::from(*n),
        _ => return None,
    };
    let saturation = match tag.get("saturation") {
        Some(Tag::Float(bits)) => f32::from_bits(*bits),
        Some(Tag::Double(bits)) => f64::from_bits(*bits) as f32,
        _ => 0.0,
    };
    Some(FoodValues { nutrition, saturation })
}

/// Food values of a stack: its own `minecraft:food` override if it has one, else the item's default.
fn food_of(host: &dyn ClientHost, stack: &ItemStack) -> Option<FoodValues> {
    if let Some(components) = stack.components() {
        for (key, value) in components.as_nbt() {
            if key.to_string_lossy() == FOOD_COMPONENT {
                return food_from_tag(value);
            }
        }
    }
    let item: ItemKey = stack.item();
    host.item_default_component(item, FOOD_COMPONENT).as_ref().and_then(food_from_tag)
}

/// Top-left corner of hunger icon `i` (0 = rightmost), following vanilla's food row:
/// right of the hotbar centre, 39 pixels above the bottom.
fn icon_pos(gui_w: f32, gui_h: f32, i: usize) -> (f32, f32) {
    let right = gui_w / 2.0 + 91.0;
    (right - i as f32 * STEP - ICON, gui_h - 39.0)
}

fn with_alpha(argb: u32, alpha: f32) -> u32 {
    let a = ((argb >> 24) as f32 * alpha.clamp(0.0, 1.0)) as u32;
    (a << 24) | (argb & 0x00FF_FFFF)
}

/// The part of the saturation outline that lies in the icon's `len` rightmost columns
/// (vanilla fills a half icon from the right too).
fn draw_outline(draw: &mut dyn mod_api::DrawContext, x: f32, y: f32, len: u8, argb: u32) {
    let start = 9u8.saturating_sub(len);
    for &(row, col, run) in &OUTLINE {
        let first = col.max(start);
        let end = col + run;
        if first < end {
            draw.fill([x + f32::from(first), y + f32::from(row), f32::from(end - first), 1.0], argb);
        }
    }
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register_gui_layers(&self, _context: &RegistrationContext, event: &mut RegisterGuiLayersEvent<'_>) {
        event.layers.push(GuiLayer {
            id: LAYER.to_owned(),
            placement: GuiLayerPlacement::Above("minecraft:player_health".to_owned()),
        });
    }

    fn gui_layer_draw(&self, host: &dyn ClientHost, event: &mut GuiLayerDrawEvent<'_>) {
        if event.layer != LAYER {
            return;
        }
        // Vanilla laid out its food row since the last frame: if not, there is nothing to draw on.
        if !self.food_row_shown.swap(false, Ordering::Relaxed) {
            return;
        }
        let hunger_effect = self.hunger_effect.load(Ordering::Relaxed);
        let Some(player) = host.local_player() else { return };
        let Some(food) = player.food(host) else { return };
        let now = FoodState { food: food.level, saturation: food.saturation, exhaustion: food.exhaustion };
        let held = LivingRef::new(player.entity())
            .hand_item(host, Hand::Main)
            .and_then(|stack| food_of(host, &stack))
            .filter(|f| f.nutrition > 0 || f.saturation > 0.0);

        let draw = &mut *event.draw;
        let [w, h] = draw.size();
        let icons = hunger_icons(now, held);
        // Seconds since start, in ticks (20 per second).
        let time = self.started.elapsed().as_secs_f32() * 20.0;
        let pulse = flash_alpha(time, 20.0, 0.45);

        // Exhaustion: a thin bar above the food row, filling from the right.
        let frac = exhaustion_fraction(now);
        if frac > 0.0 {
            let (left, top) = icon_pos(w, h, ICONS - 1);
            let full = ICONS as f32 * STEP + 1.0;
            let width = full * frac;
            draw.fill([left + full - width, top - 2.0, width, 1.0], 0xA0FF_FFFF);
        }

        for (i, icon) in icons.iter().enumerate() {
            let (x, y) = icon_pos(w, h, i);
            // Hunger preview: icons the held food would fill, flashing.
            if held.is_some() && icon.preview != icon.food {
                // Vanilla's own icon, fading in and out; a plain shape if the sprite is missing.
                let sprite = match (icon.preview, hunger_effect) {
                    (Fill::Full, false) => Some("gui/sprites/hud/food_full"),
                    (Fill::Half, false) => Some("gui/sprites/hud/food_half"),
                    (Fill::Full, true) => Some("gui/sprites/hud/food_full_hunger"),
                    (Fill::Half, true) => Some("gui/sprites/hud/food_half_hunger"),
                    (Fill::Empty, _) => None,
                };
                if let Some(name) = sprite {
                    let tint = with_alpha(0xFFFF_FFFF, pulse);
                    if !draw.sprite(name, [0.0, 0.0, ICON, ICON], [x, y, ICON, ICON], Some(tint)) {
                        let half = icon.preview == Fill::Half;
                        let width = if half { ICON / 2.0 } else { ICON };
                        let left = if half { x + ICON / 2.0 } else { x };
                        draw.fill([left + 1.0, y + 1.0, width - 2.0, ICON - 2.0], with_alpha(0xFFFF_B030, pulse));
                    }
                }
            }
            // Saturation: the icon's outline turns gold, over as many columns as this icon holds.
            let sat = if held.is_some() { icon.saturation_preview.max(icon.saturation) } else { icon.saturation };
            if sat > 0.0 {
                let alpha = if held.is_some() && icon.saturation_preview > icon.saturation { pulse } else { 1.0 };
                let len = (ICON * sat.min(1.0)).round() as u8;
                draw_outline(draw, x, y, len, with_alpha(SATURATION_GOLD, alpha));
            }
        }
    }

    fn health_hud(&self, _host: &mut dyn ClientHost, event: &mut HealthHudEvent<'_>) -> Option<Vec<GuiDraw>> {
        // A ridden animal's hearts take the food row's place.
        self.food_row_shown.store(event.inputs.vehicle_hearts == 0, Ordering::Relaxed);
        self.hunger_effect.store(event.inputs.hunger, Ordering::Relaxed);
        // Vanilla draws its rows as usual.
        None
    }

    fn item_tooltip(&self, host: &dyn ClientHost, event: &mut ItemTooltipEvent<'_>) {
        let Some(food) = food_of(host, event.stack) else { return };
        let t = tooltip_values(food);
        let shanks = t.full_shanks as f32 + if t.half_shank { 0.5 } else { 0.0 };
        let line = format!("Hunger +{shanks}   Saturation +{:.1}", t.saturation);
        event.lines.push((Text::literal(line), 0xFFFF_AA00));
    }
}
