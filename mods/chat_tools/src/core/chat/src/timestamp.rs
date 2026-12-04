//! Timestamp prefixes.
//!
//! Pattern tokens: `HH` (00–23), `H` (0–23), `hh` (01–12), `h` (1–12), `mm`, `ss`, `a`
//! (AM/PM). Text between single quotes is copied as is (`''` is a quote). Anything else is
//! copied unchanged. The caller supplies the local time.

use std::fmt::Write;

/// A local time of day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    /// Hour, 0–23.
    pub hour: u8,
    /// Minute, 0–59.
    pub minute: u8,
    /// Second, 0–59.
    pub second: u8,
}

/// A parsed pattern, to format many messages without re-parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    Hour24 { pad: bool },
    Hour12 { pad: bool },
    Minute,
    Second,
    AmPm,
}

impl Pattern {
    /// Parses a pattern such as `"[HH:mm]"`.
    pub fn parse(pattern: &str) -> Self {
        let chars: Vec<char> = pattern.chars().collect();
        let mut parts = Vec::new();
        let mut text = String::new();
        let mut i = 0;
        let flush = |text: &mut String, parts: &mut Vec<Part>| {
            if !text.is_empty() {
                parts.push(Part::Text(std::mem::take(text)));
            }
        };
        while i < chars.len() {
            let c = chars[i];
            let run = chars[i..].iter().take_while(|&&x| x == c).count();
            match c {
                '\'' => {
                    if run >= 2 && i + 1 < chars.len() && chars[i + 1] == '\'' {
                        text.push('\'');
                        i += 2;
                        continue;
                    }
                    i += 1;
                    while i < chars.len() {
                        if chars[i] == '\'' {
                            if i + 1 < chars.len() && chars[i + 1] == '\'' {
                                text.push('\'');
                                i += 2;
                                continue;
                            }
                            i += 1;
                            break;
                        }
                        text.push(chars[i]);
                        i += 1;
                    }
                }
                'H' | 'h' | 'm' | 's' | 'a' => {
                    flush(&mut text, &mut parts);
                    let part = match c {
                        'H' => Part::Hour24 { pad: run >= 2 },
                        'h' => Part::Hour12 { pad: run >= 2 },
                        'm' => Part::Minute,
                        's' => Part::Second,
                        _ => Part::AmPm,
                    };
                    parts.push(part);
                    i += if c == 'a' { 1 } else { run.min(2) };
                }
                _ => {
                    text.push(c);
                    i += 1;
                }
            }
        }
        flush(&mut text, &mut parts);
        Pattern { parts }
    }

    /// Writes the timestamp into `out` (reuse the buffer to avoid allocating).
    pub fn format_into(&self, t: LocalTime, out: &mut String) {
        for p in &self.parts {
            // Writing to a String cannot fail.
            let _ = match p {
                Part::Text(s) => {
                    out.push_str(s);
                    Ok(())
                }
                Part::Hour24 { pad: true } => write!(out, "{:02}", t.hour),
                Part::Hour24 { pad: false } => write!(out, "{}", t.hour),
                Part::Hour12 { pad } => {
                    let h = match t.hour % 12 {
                        0 => 12,
                        h => h,
                    };
                    if *pad {
                        write!(out, "{h:02}")
                    } else {
                        write!(out, "{h}")
                    }
                }
                Part::Minute => write!(out, "{:02}", t.minute),
                Part::Second => write!(out, "{:02}", t.second),
                Part::AmPm => {
                    out.push_str(if t.hour < 12 { "AM" } else { "PM" });
                    Ok(())
                }
            };
        }
    }

    /// The timestamp as a new string.
    pub fn format(&self, t: LocalTime) -> String {
        let mut s = String::new();
        self.format_into(t, &mut s);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: LocalTime = LocalTime { hour: 14, minute: 5, second: 9 };

    #[test]
    fn common_patterns() {
        assert_eq!(Pattern::parse("[HH:mm]").format(T), "[14:05]");
        assert_eq!(Pattern::parse("HH:mm:ss").format(T), "14:05:09");
        assert_eq!(Pattern::parse("h:mm a").format(T), "2:05 PM");
        assert_eq!(Pattern::parse("hh'h'mm").format(LocalTime { hour: 0, minute: 30, second: 0 }), "12h30");
        assert_eq!(Pattern::parse("'It''s' H").format(LocalTime { hour: 7, minute: 0, second: 0 }), "It's 7");
    }
}
