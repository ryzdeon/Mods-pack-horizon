//! Chat helpers for a Chat Tools-like mod.
//!
//! * [`timestamp`]: `[HH:mm]`-style prefixes;
//! * [`mention`]: finds the player's name (and aliases) in a message;
//! * [`filter`]: hide, highlight or rewrite messages with plain or regex rules;
//! * [`history`]: a longer chat history that can stack repeated messages;
//! * [`localtime`]: the system time zone, to show timestamps in local time;
//! * [`strip_formatting`]: plain text for copying a message.
//!
//! Chat Tools is GPL-3.0; this is an independent implementation (no code copied).

pub mod filter;
pub mod history;
pub use hp_localtime as localtime;
pub mod mention;
pub mod timestamp;

/// Removes legacy `§` formatting codes (`§a`, `§l`, …) to copy a message as plain text.
pub fn strip_formatting(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_section_codes() {
        assert_eq!(strip_formatting("§aHello §lworld§r!"), "Hello world!");
        assert_eq!(strip_formatting("trailing §"), "trailing ");
        assert_eq!(strip_formatting("no codes"), "no codes");
    }
}
