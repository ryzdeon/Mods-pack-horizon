//! Message filters: hide, highlight or rewrite messages.

use std::borrow::Cow;
use std::fmt;

use regex::{Regex, RegexBuilder};

/// What a rule does when it matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterAction {
    /// Do not show the message.
    Hide,
    /// Show it with this background colour (`0xRRGGBB`).
    Highlight(u32),
    /// Replace each match with this text (`$1`… refer to regex groups).
    Replace(String),
}

/// One rule, as stored in the config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterRule {
    /// Text or regular expression to look for.
    pub pattern: String,
    /// `pattern` is a regular expression.
    pub regex: bool,
    /// Ignore case.
    pub ignore_case: bool,
    /// Action.
    pub action: FilterAction,
}

/// A rule whose pattern is invalid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidRule {
    /// Index of the rule.
    pub index: usize,
    /// Why it failed.
    pub reason: String,
}

impl fmt::Display for InvalidRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "rule {}: {}", self.index + 1, self.reason)
    }
}

impl std::error::Error for InvalidRule {}

/// Compiled rules.
#[derive(Debug, Clone, Default)]
pub struct ChatFilter {
    rules: Vec<(Regex, FilterAction)>,
}

/// Result of [`ChatFilter::apply`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome<'a> {
    /// The message must not be shown.
    pub hidden: bool,
    /// Text after replacements.
    pub text: Cow<'a, str>,
    /// Highlight colour of the first matching highlight rule.
    pub highlight: Option<u32>,
}

impl ChatFilter {
    /// Compiles the rules. Invalid ones are reported; the others still work.
    pub fn compile(rules: &[FilterRule]) -> (Self, Vec<InvalidRule>) {
        let mut compiled = Vec::with_capacity(rules.len());
        let mut errors = Vec::new();
        for (index, r) in rules.iter().enumerate() {
            if r.pattern.is_empty() {
                errors.push(InvalidRule { index, reason: "empty pattern".into() });
                continue;
            }
            let source = if r.regex { r.pattern.clone() } else { regex::escape(&r.pattern) };
            match RegexBuilder::new(&source).case_insensitive(r.ignore_case).size_limit(1 << 20).build() {
                Ok(re) => compiled.push((re, r.action.clone())),
                Err(e) => errors.push(InvalidRule { index, reason: e.to_string() }),
            }
        }
        (ChatFilter { rules: compiled }, errors)
    }

    /// Applies the rules in order. A hide rule stops processing.
    pub fn apply<'a>(&self, message: &'a str) -> Outcome<'a> {
        let mut text: Cow<'a, str> = Cow::Borrowed(message);
        let mut highlight = None;
        for (re, action) in &self.rules {
            if !re.is_match(&text) {
                continue;
            }
            match action {
                FilterAction::Hide => return Outcome { hidden: true, text, highlight },
                FilterAction::Highlight(color) => {
                    highlight.get_or_insert(*color);
                }
                FilterAction::Replace(with) => {
                    let replaced = re.replace_all(&text, with.as_str()).into_owned();
                    text = Cow::Owned(replaced);
                }
            }
        }
        Outcome { hidden: false, text, highlight }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(pattern: &str, regex: bool, action: FilterAction) -> FilterRule {
        FilterRule { pattern: pattern.into(), regex, ignore_case: true, action }
    }

    #[test]
    fn hide_highlight_replace() {
        let (f, errors) = ChatFilter::compile(&[
            rule("[Ad]", false, FilterAction::Hide),
            rule("diamond", false, FilterAction::Highlight(0x00ffff)),
            rule(r"\bnoob\b", true, FilterAction::Replace("***".into())),
        ]);
        assert!(errors.is_empty());
        assert!(f.apply("[AD] buy now").hidden);
        let o = f.apply("Found DIAMOND, noob");
        assert!(!o.hidden);
        assert_eq!(o.highlight, Some(0x00ffff));
        assert_eq!(o.text, "Found DIAMOND, ***");
        assert!(matches!(f.apply("plain").text, Cow::Borrowed(_)));
    }

    #[test]
    fn invalid_rules_are_reported_not_fatal() {
        let (f, errors) = ChatFilter::compile(&[
            rule("(", true, FilterAction::Hide),
            rule("", false, FilterAction::Hide),
            rule("spam", false, FilterAction::Hide),
        ]);
        assert_eq!(errors.iter().map(|e| e.index).collect::<Vec<_>>(), vec![0, 1]);
        assert!(f.apply("spam").hidden);
    }
}
