//! Modern UI: a lighter, modern look for in-game screens and tooltips (Modern UI-like, partial).
//!
//! * Behind the inventory, chests, books and the other in-game screens, vanilla's dark
//!   gradient gives way to the game's own background blur and a light veil. The blur follows
//!   the player's "Menu Background Blur" option: at 0 nothing is blurred, and nothing costs.
//! * Tooltips get a dark background and a soft gradient border. A tooltip style a resource
//!   pack or an item gives (`tooltip_style`) is kept.
//!
//! Not covered: Modern UI's own widgets, fonts and animations; the game's API does not let a
//! mod restyle vanilla's buttons. Settings in `config/modern_ui-client.toml`. Client-side only.

use std::sync::Mutex;

use mod_api::{
    self, ClientHost, Config, ConfigKind, ConfigLoadingEvent, ConfigReloadingEvent, Flow, HostSide, Hooks,
    RegisterConfigsEvent, RenderTooltipTextureEvent, ScreenTransparentBackgroundEvent,
};

const MOD_ID: &str = "modern_ui";

const DEFAULT_CONFIG: &str = "\
# Modern UI (modern_ui). Saved changes apply in game within a second.

# Replace the dark background behind in-game screens: true or false.
screen_background = true

# Blur the world behind in-game screens (uses the game's Menu Background Blur option;
# set that option to 0 to keep the veil without the blur): true or false.
blur = true

# Veil over the blurred world, as ARGB hex (alpha first).
veil = \"0x50101018\"

# Restyle tooltips: true or false.
tooltips = true

# Tooltip colours, as ARGB hex.
tooltip_background = \"0xF0121218\"
tooltip_border_top = \"0xFF9A9AB4\"
tooltip_border_bottom = \"0xFF3C3C50\"
";

#[derive(Clone, Copy)]
struct Settings {
    screen_background: bool,
    blur: bool,
    veil: u32,
    tooltips: bool,
    tooltip_background: u32,
    tooltip_border_top: u32,
    tooltip_border_bottom: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            screen_background: true,
            blur: true,
            veil: 0x5010_1018,
            tooltips: true,
            tooltip_background: 0xF012_1218,
            tooltip_border_top: 0xFF9A_9AB4,
            tooltip_border_bottom: 0xFF3C_3C50,
        }
    }
}

fn hex(value: &str) -> Option<u32> {
    let v = value.trim_start_matches("0x").trim_start_matches("0X").trim_start_matches('#');
    match v.len() {
        8 => u32::from_str_radix(v, 16).ok(),
        6 => u32::from_str_radix(v, 16).ok().map(|rgb| 0xFF00_0000 | rgb),
        _ => None,
    }
}

fn parse_settings(text: &str) -> Settings {
    let mut s = Settings::default();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim().trim_matches('"').trim();
        match key.trim() {
            "screen_background" => s.screen_background = value != "false",
            "blur" => s.blur = value != "false",
            "tooltips" => s.tooltips = value != "false",
            "veil" => s.veil = hex(value).unwrap_or(s.veil),
            "tooltip_background" => s.tooltip_background = hex(value).unwrap_or(s.tooltip_background),
            "tooltip_border_top" => s.tooltip_border_top = hex(value).unwrap_or(s.tooltip_border_top),
            "tooltip_border_bottom" => s.tooltip_border_bottom = hex(value).unwrap_or(s.tooltip_border_bottom),
            _ => {}
        }
    }
    s
}

#[derive(Default)]
struct Mod {
    settings: Mutex<Settings>,
}

impl Mod {
    fn settings(&self) -> Settings {
        self.settings.lock().map(|s| *s).unwrap_or_default()
    }

    fn load_settings(&self, mod_id: &str, text: &str) {
        if mod_id == MOD_ID {
            if let Ok(mut s) = self.settings.lock() {
                *s = parse_settings(text);
            }
        }
    }
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register_configs(&self, _host: HostSide, event: &mut RegisterConfigsEvent<'_>) {
        event.configs.push(Config::new(MOD_ID, ConfigKind::Client, DEFAULT_CONFIG));
    }

    fn config_loading(&self, _host: HostSide, event: &mut ConfigLoadingEvent<'_>) {
        self.load_settings(&event.config.mod_id, &event.config.text);
    }

    fn config_reloading(&self, _host: HostSide, event: &mut ConfigReloadingEvent<'_>) {
        self.load_settings(&event.config.mod_id, &event.config.text);
    }

    fn screen_transparent_background(&self, host: &dyn ClientHost, event: &mut ScreenTransparentBackgroundEvent<'_>) -> Flow {
        let s = self.settings();
        if !s.screen_background {
            return Flow::Continue;
        }
        if s.blur && host.menu_blur_radius() > 0.0 {
            host.apply_screen_blur();
        }
        let [w, h] = event.batch.size();
        event.batch.fill([0.0, 0.0, w, h], s.veil);
        event.cancelled = true;
        Flow::Cancel
    }

    fn render_tooltip_texture(&self, _host: &dyn ClientHost, event: &mut RenderTooltipTextureEvent<'_>) {
        let s = self.settings();
        // A style from a resource pack or the item stays.
        if !s.tooltips || event.texture.is_some() {
            return;
        }
        event.background = s.tooltip_background;
        event.border_top = s.tooltip_border_top;
        event.border_bottom = s.tooltip_border_bottom;
    }
}
