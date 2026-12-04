//! A HUD clock that never changes width.
//!
//! Every digit gets a slot as wide as the widest digit, so `21:59` and `22:00` take the same
//! space and the box around them stays put when the minute changes.
//!
//! [`parse_config`] reads the clock's settings file (`config/hud_clock-client.toml`):
//! simple `key = value` lines, `#` comments, unknown keys ignored.

pub use hp_localtime::{local_time, system_utc_offset, LocalTime};

/// Where the clock sits on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corner {
    /// Top left corner.
    TopLeft,
    /// Top right corner (the default).
    TopRight,
    /// Bottom left corner.
    BottomLeft,
    /// Bottom right corner.
    BottomRight,
}

/// The clock's settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockConfig {
    /// Show the clock at all.
    pub enabled: bool,
    /// Where it sits.
    pub corner: Corner,
    /// `1:05 PM` instead of `13:05`.
    pub twelve_hour: bool,
    /// Show the seconds.
    pub seconds: bool,
    /// Draw a dark box behind the time (else the text gets a shadow).
    pub background: bool,
}

impl Default for ClockConfig {
    fn default() -> Self {
        ClockConfig { enabled: true, corner: Corner::TopRight, twelve_hour: false, seconds: false, background: true }
    }
}

/// The settings file written when it is missing.
pub const DEFAULT_CONFIG: &str = "\
# HUD clock (hud_clock). Saved changes apply in game within a second.

# Show the clock: true or false.
enabled = true

# Corner: top_left, top_right, bottom_left or bottom_right.
corner = \"top_right\"

# Hours: \"24h\" (13:05) or \"12h\" (1:05 PM).
format = \"24h\"

# Show the seconds: true or false.
seconds = false

# Dark box behind the time: true or false (false draws a text shadow instead).
background = true
";

fn parse_bool(value: &str) -> Option<bool> {
    match value {
        "true" | "yes" | "on" => Some(true),
        "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Reads the settings; a missing or unreadable value keeps its default.
pub fn parse_config(text: &str) -> ClockConfig {
    let mut cfg = ClockConfig::default();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once('=') else { continue };
        let key = key.trim();
        let value = value.trim().trim_matches('"').trim().to_ascii_lowercase();
        match key {
            "enabled" => cfg.enabled = parse_bool(&value).unwrap_or(cfg.enabled),
            "seconds" => cfg.seconds = parse_bool(&value).unwrap_or(cfg.seconds),
            "background" => cfg.background = parse_bool(&value).unwrap_or(cfg.background),
            "format" => match value.as_str() {
                "12h" | "12" => cfg.twelve_hour = true,
                "24h" | "24" => cfg.twelve_hour = false,
                _ => {}
            },
            "corner" => {
                cfg.corner = match value.as_str() {
                    "top_left" => Corner::TopLeft,
                    "top_right" => Corner::TopRight,
                    "bottom_left" => Corner::BottomLeft,
                    "bottom_right" => Corner::BottomRight,
                    _ => cfg.corner,
                }
            }
            _ => {}
        }
    }
    cfg
}

/// One slot of the clock text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// A digit 0–9, drawn centred in a slot as wide as the widest digit.
    Digit(u8),
    /// The `:` between hours, minutes and seconds.
    Colon,
}

/// The clock text as slots: `HH:MM` or `HH:MM:SS` (8 slots at most), how many are used, and
/// for the 12-hour format whether it is PM. Hours always take two slots (`01:05 PM`), so the
/// width never changes.
pub fn slots(t: LocalTime, cfg: &ClockConfig) -> ([Slot; 8], usize, Option<bool>) {
    let (hour, pm) = if cfg.twelve_hour {
        let h = t.hour % 12;
        (if h == 0 { 12 } else { h }, Some(t.hour >= 12))
    } else {
        (t.hour, None)
    };
    let mut out = [Slot::Colon; 8];
    let mut n = 0;
    let push_pair = |v: u8, out: &mut [Slot; 8], n: &mut usize| {
        out[*n] = Slot::Digit(v / 10 % 10);
        out[*n + 1] = Slot::Digit(v % 10);
        *n += 2;
    };
    push_pair(hour, &mut out, &mut n);
    out[n] = Slot::Colon;
    n += 1;
    push_pair(t.minute, &mut out, &mut n);
    if cfg.seconds {
        out[n] = Slot::Colon;
        n += 1;
        push_pair(t.second, &mut out, &mut n);
    }
    (out, n, pm)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: LocalTime = LocalTime { hour: 13, minute: 5, second: 9 };

    #[test]
    fn slots_24h_and_12h() {
        let cfg = ClockConfig::default();
        let (s, n, pm) = slots(T, &cfg);
        assert_eq!(&s[..n], &[Slot::Digit(1), Slot::Digit(3), Slot::Colon, Slot::Digit(0), Slot::Digit(5)]);
        assert_eq!(pm, None);

        let cfg = ClockConfig { twelve_hour: true, seconds: true, ..ClockConfig::default() };
        let (s, n, pm) = slots(T, &cfg);
        assert_eq!(n, 8);
        assert_eq!(&s[..2], &[Slot::Digit(0), Slot::Digit(1)]);
        assert_eq!(&s[6..8], &[Slot::Digit(0), Slot::Digit(9)]);
        assert_eq!(pm, Some(true));
        let midnight = LocalTime { hour: 0, minute: 0, second: 0 };
        let (s, _, pm) = slots(midnight, &cfg);
        assert_eq!(&s[..2], &[Slot::Digit(1), Slot::Digit(2)]);
        assert_eq!(pm, Some(false));
    }

    #[test]
    fn same_slot_count_every_minute() {
        let cfg = ClockConfig::default();
        for hour in 0..24 {
            for minute in 0..60 {
                let (_, n, _) = slots(LocalTime { hour, minute, second: 0 }, &cfg);
                assert_eq!(n, 5);
            }
        }
    }

    #[test]
    fn config_parsing() {
        assert_eq!(parse_config(DEFAULT_CONFIG), ClockConfig::default());
        let cfg = parse_config("corner = \"bottom_left\"\nformat = 12h # comment\nseconds = yes\nbackground=false\nbogus = 1\n");
        assert_eq!(cfg.corner, Corner::BottomLeft);
        assert!(cfg.twelve_hour && cfg.seconds && !cfg.background && cfg.enabled);
        // Bad values keep the defaults.
        let cfg = parse_config("corner = middle\nenabled = maybe\n");
        assert_eq!(cfg, ClockConfig::default());
        assert!(!parse_config("enabled = false").enabled);
    }
}
