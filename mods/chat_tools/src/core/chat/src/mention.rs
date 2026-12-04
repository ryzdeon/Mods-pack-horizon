//! Finds the player's name or aliases in a chat message.
//!
//! A match must stand alone: the characters around it must not be letters, digits or `_`
//! (so `Bob` matches in `hi Bob!` but not in `Bobby`).

use std::ops::Range;

use regex::{Regex, RegexBuilder};

/// Matcher for a set of names.
#[derive(Debug, Clone)]
pub struct MentionMatcher {
    regex: Option<Regex>,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl MentionMatcher {
    /// Builds a matcher. Empty names are ignored; with no name left, nothing ever matches.
    pub fn new<S: AsRef<str>>(names: &[S], case_sensitive: bool) -> Self {
        let mut alternatives: Vec<String> =
            names.iter().map(|n| n.as_ref().trim()).filter(|n| !n.is_empty()).map(regex::escape).collect();
        // Longest first, so "Bob_2" wins over "Bob".
        alternatives.sort_by_key(|a| std::cmp::Reverse(a.len()));
        let regex = if alternatives.is_empty() {
            None
        } else {
            RegexBuilder::new(&alternatives.join("|")).case_insensitive(!case_sensitive).build().ok()
        };
        MentionMatcher { regex }
    }

    /// Byte ranges of every standalone mention in `text`.
    pub fn find(&self, text: &str) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let Some(re) = &self.regex else { return out };
        let mut start = 0;
        while start <= text.len() {
            let Some(m) = re.find_at(text, start) else { break };
            let before_ok = text[..m.start()].chars().next_back().is_none_or(|c| !is_word(c));
            let after_ok = text[m.end()..].chars().next().is_none_or(|c| !is_word(c));
            if before_ok && after_ok && !m.is_empty() {
                out.push(m.range());
                start = m.end();
            } else {
                // Retry one character later, in case a shorter alternative fits.
                start = m.start() + text[m.start()..].chars().next().map_or(1, char::len_utf8);
            }
        }
        out
    }

    /// True if `text` mentions one of the names.
    pub fn is_mentioned(&self, text: &str) -> bool {
        !self.find(text).is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_words_only() {
        let m = MentionMatcher::new(&["Bob"], false);
        assert_eq!(m.find("hi bob!"), vec![3..6]);
        assert!(!m.is_mentioned("Bobby is here"));
        assert!(!m.is_mentioned("x_bob"));
        assert_eq!(m.find("BOB, bob"), vec![0..3, 5..8]);
    }

    #[test]
    fn case_sensitive_and_aliases() {
        let m = MentionMatcher::new(&["Bob", "  ", "le chef"], true);
        assert!(!m.is_mentioned("bob"));
        assert!(m.is_mentioned("où est le chef ?"));
        assert!(!MentionMatcher::new::<&str>(&[], false).is_mentioned("anything"));
    }

    #[test]
    fn longer_alias_wins_and_retry_finds_later_match() {
        let m = MentionMatcher::new(&["Bob", "Bob_2"], false);
        assert_eq!(m.find("hey Bob_2"), vec![4..9]);
        assert_eq!(m.find("Bobby Bob"), vec![6..9]);
    }

    #[test]
    fn regex_metacharacters_are_literal() {
        let m = MentionMatcher::new(&["a.b"], false);
        assert!(!m.is_mentioned("axb"));
        assert!(m.is_mentioned("ping a.b"));
    }
}
