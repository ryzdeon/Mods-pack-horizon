//! HUD Clock: the computer's local time in a corner of the HUD.
//!
//! Every digit is drawn in a slot as wide as the widest digit, so the box keeps its size and
//! place when the minute changes (`21:59` → `22:00`). The time is read at most four times a
//! second, and the time zone (the system's TZif file) at most once a minute.
//!
//! Settings: `config/hud_clock-client.toml` (corner, 12/24 h, seconds, background), written
//! with its defaults when missing; saved changes apply in game within a second.
//! Hidden with the rest of the HUD (F1). Client-side only; reads nothing but the system clock
//! and time zone, writes nothing but its settings file.

use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use hp_clock::{parse_config, slots, ClockConfig, Corner, LocalTime, Slot, DEFAULT_CONFIG};
use mod_api::{
    self, ClientHost, Config, ConfigKind, ConfigLoadingEvent, ConfigReloadingEvent, GuiLayer, GuiLayerDrawEvent,
    GuiLayerPlacement, Hooks, HostSide, RegisterConfigsEvent, RegisterGuiLayersEvent, RegistrationContext,
};

const MOD_ID: &str = "hud_clock";
const LAYER: &str = "hud_clock:clock";

/// Space between the box and the screen's edge, and between the box and the text.
const MARGIN: f32 = 2.0;
const PAD: f32 = 2.0;
/// Line height of the font.
const TEXT_H: f32 = 8.0;
const BACKGROUND: u32 = 0x9030_3030;
const TEXT: u32 = 0xFFFF_FFFF;

const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

struct Clock {
    /// When the time was last read.
    read_at: Option<Instant>,
    time: LocalTime,
    /// The UTC offset, and when it was read (Unix seconds).
    offset: Option<(i64, i32)>,
}

struct Mod {
    config: Mutex<ClockConfig>,
    clock: Mutex<Clock>,
}

impl Default for Mod {
    fn default() -> Self {
        Mod {
            config: Mutex::new(ClockConfig::default()),
            clock: Mutex::new(Clock { read_at: None, time: LocalTime { hour: 0, minute: 0, second: 0 }, offset: None }),
        }
    }
}

impl Mod {
    fn load_config(&self, mod_id: &str, text: &str) {
        if mod_id != MOD_ID {
            return;
        }
        if let Ok(mut cfg) = self.config.lock() {
            *cfg = parse_config(text);
        }
    }

    /// The local time, read again when the last read is a quarter of a second old.
    fn now(&self) -> Option<LocalTime> {
        let mut c = self.clock.lock().ok()?;
        if c.read_at.is_none_or(|at| at.elapsed().as_millis() >= 250) {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
            let offset = match c.offset {
                Some((at, off)) if (0..60).contains(&(now - at)) => off,
                _ => {
                    let off = hp_clock::system_utc_offset(now);
                    c.offset = Some((now, off));
                    off
                }
            };
            c.time = hp_clock::local_time(now, offset);
            c.read_at = Some(Instant::now());
        }
        Some(c.time)
    }
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register_configs(&self, _host: HostSide, event: &mut RegisterConfigsEvent<'_>) {
        event.configs.push(Config::new(MOD_ID, ConfigKind::Client, DEFAULT_CONFIG));
    }

    fn config_loading(&self, _host: HostSide, event: &mut ConfigLoadingEvent<'_>) {
        self.load_config(&event.config.mod_id, &event.config.text);
    }

    fn config_reloading(&self, _host: HostSide, event: &mut ConfigReloadingEvent<'_>) {
        self.load_config(&event.config.mod_id, &event.config.text);
    }

    fn register_gui_layers(&self, _context: &RegistrationContext, event: &mut RegisterGuiLayersEvent<'_>) {
        // Above everything vanilla draws, the tab list included.
        event.layers.push(GuiLayer { id: LAYER.to_owned(), placement: GuiLayerPlacement::AboveAll });
    }

    fn gui_layer_draw(&self, _host: &dyn ClientHost, event: &mut GuiLayerDrawEvent<'_>) {
        if event.layer != LAYER {
            return;
        }
        let Some(cfg) = self.config.lock().ok().map(|c| *c) else { return };
        if !cfg.enabled {
            return;
        }
        let Some(time) = self.now() else { return };
        let (slots, count, pm) = slots(time, &cfg);

        let draw = &mut *event.draw;
        let [w, h] = draw.size();
        // Slot widths from the font in use (a resource pack can change it).
        let digit_w = DIGITS.iter().map(|d| draw.text_width(d)).fold(0.0, f32::max);
        let colon_w = draw.text_width(":");
        let suffix_w = if pm.is_some() { draw.text_width(" ") + draw.text_width("AM").max(draw.text_width("PM")) } else { 0.0 };
        let text_w: f32 =
            slots[..count].iter().map(|s| if *s == Slot::Colon { colon_w } else { digit_w }).sum::<f32>() + suffix_w;

        let box_w = text_w + 2.0 * PAD;
        let box_h = TEXT_H + 2.0 * PAD;
        let x = match cfg.corner {
            Corner::TopLeft | Corner::BottomLeft => MARGIN,
            Corner::TopRight | Corner::BottomRight => w - box_w - MARGIN,
        };
        let y = match cfg.corner {
            Corner::TopLeft | Corner::TopRight => MARGIN,
            Corner::BottomLeft | Corner::BottomRight => h - box_h - MARGIN,
        };
        if cfg.background {
            draw.fill([x, y, box_w, box_h], BACKGROUND);
        }
        let shadow = !cfg.background;
        let mut cx = x + PAD;
        let ty = y + PAD;
        for slot in &slots[..count] {
            match *slot {
                Slot::Digit(d) => {
                    let glyph = DIGITS[usize::from(d % 10)];
                    // Centred in its slot.
                    let gx = cx + ((digit_w - draw.text_width(glyph)) / 2.0).round();
                    draw.text(glyph, [gx, ty], TEXT, shadow);
                    cx += digit_w;
                }
                Slot::Colon => {
                    draw.text(":", [cx, ty], TEXT, shadow);
                    cx += colon_w;
                }
            }
        }
        if let Some(pm) = pm {
            cx += draw.text_width(" ");
            draw.text(if pm { "PM" } else { "AM" }, [cx, ty], TEXT, shadow);
        }
    }
}
