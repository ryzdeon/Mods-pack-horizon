//! Who wrote a chat line, when the server sends it as plain system text.
//!
//! Signed player chat names its sender; many servers (plugins, proxies) send chat as system
//! text instead: `<Steve> hi`, `[Admin] Steve: hi`, `Steve » hi`. [`sender_in`] looks at the
//! first words of such a line for the name of a player in the tab list.
//!
//! Chat Heads (MPL-2.0) is the model; this is an independent implementation.

/// How many words from the start of a line are looked at (a rank tag or two, then the name).
/// Numbers (a timestamp's `12`, `00`) do not count.
const MAX_WORDS: usize = 3;

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The index in `names` of the player who wrote `line`, if one of the first words is exactly a
/// player's name (case-insensitive, as names are). Names shorter than 3 characters are ignored:
/// they match too many ordinary words.
pub fn sender_in<S: AsRef<str>>(line: &str, names: &[S]) -> Option<usize> {
    line.split(|c: char| !is_name_char(c))
        .filter(|w| !w.is_empty() && !w.bytes().all(|b| b.is_ascii_digit()))
        .take(MAX_WORDS)
        .find_map(|word| {
            names.iter().position(|n| {
                let n = n.as_ref();
                n.len() >= 3 && n.eq_ignore_ascii_case(word)
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 3] = ["Steve", "alex_99", "Bo"];

    #[test]
    fn finds_the_sender_in_common_formats() {
        assert_eq!(sender_in("<Steve> hello", &NAMES), Some(0));
        assert_eq!(sender_in("[Admin] alex_99: hi", &NAMES), Some(1));
        assert_eq!(sender_in("[12:00] [VIP] steve » yo", &NAMES), Some(0));
    }

    #[test]
    fn ignores_names_deep_in_the_line_and_short_names() {
        assert_eq!(sender_in("Server restarting soon, Steve", &NAMES), None);
        assert_eq!(sender_in("Bo: hi", &NAMES), None);
        assert_eq!(sender_in("Steven joined", &NAMES), None);
        assert_eq!(sender_in("", &NAMES), None);
    }
}
