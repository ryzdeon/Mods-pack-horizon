//! Reader for Java `.properties` files, the format of OptiFine resource-pack rules.
//!
//! Supported: `key=value` and `key: value`, `#` and `!` comments, blank lines,
//! lines continued with a trailing backslash, and the escapes `\t`, `\n`, `\r`, `\f`,
//! `\uXXXX`, `\\`, `\=`, `\:` and `\ `. Later keys replace earlier ones, as in Java.
//! Also holds small parsers shared by OptiFine formats (lists, ranges, booleans).

use std::collections::BTreeMap;

/// Parsed properties, sorted by key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Properties {
    map: BTreeMap<String, String>,
}

impl Properties {
    /// Parses the text of a `.properties` file. Never fails: malformed lines are kept as
    /// a key with an empty value, like Java does.
    pub fn parse(text: &str) -> Self {
        let mut map = BTreeMap::new();
        let mut logical = String::new();
        let mut continuing = false;
        for raw in text.lines() {
            let line = if continuing { raw.trim_start() } else { raw };
            if !continuing {
                let t = line.trim_start();
                if t.is_empty() || t.starts_with('#') || t.starts_with('!') {
                    continue;
                }
            }
            // A line ends with a continuation if it ends with an odd number of backslashes.
            let trailing = line.chars().rev().take_while(|c| *c == '\\').count();
            if trailing % 2 == 1 {
                logical.push_str(&line[..line.len() - 1]);
                continuing = true;
                continue;
            }
            logical.push_str(line);
            continuing = false;
            let (k, v) = split_key_value(&logical);
            map.insert(k, v);
            logical.clear();
        }
        if !logical.is_empty() {
            let (k, v) = split_key_value(&logical);
            map.insert(k, v);
        }
        Properties { map }
    }

    /// Value of a key.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.map.get(key).map(String::as_str)
    }

    /// Value of a key, trimmed, if present and not blank.
    pub fn get_nonempty(&self, key: &str) -> Option<&str> {
        self.get(key).map(str::trim).filter(|v| !v.is_empty())
    }

    /// All keys and values.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.map.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// Keys starting with `prefix`, with the prefix removed.
    pub fn with_prefix<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        self.iter().filter_map(move |(k, v)| k.strip_prefix(prefix).map(|rest| (rest, v)))
    }

    /// True if the key is present.
    pub fn contains(&self, key: &str) -> bool {
        self.map.contains_key(key)
    }
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('f') => out.push('\u{c}'),
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(ch) => out.push(ch),
                    None => out.push_str(&hex),
                }
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

fn split_key_value(line: &str) -> (String, String) {
    let line = line.trim_start();
    let mut escaped = false;
    let mut key_end = line.len();
    for (i, c) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '=' | ':' | ' ' | '\t' | '\u{c}' => {
                key_end = i;
                break;
            }
            _ => {}
        }
    }
    let key = unescape(&line[..key_end]);
    let mut rest = line[key_end..].trim_start_matches([' ', '\t', '\u{c}']);
    if let Some(r) = rest.strip_prefix(['=', ':']) {
        rest = r.trim_start_matches([' ', '\t', '\u{c}']);
    }
    (key, unescape(rest))
}

/// Splits a list on whitespace (and commas, which some packs use).
pub fn split_list(value: &str) -> impl Iterator<Item = &str> {
    value.split(|c: char| c.is_whitespace() || c == ',').filter(|s| !s.is_empty())
}

/// Parses `true`/`false` (ignoring case and surrounding spaces).
pub fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// An inclusive integer range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntRange {
    /// Lowest value.
    pub min: i32,
    /// Highest value.
    pub max: i32,
}

impl IntRange {
    /// True if `v` is in the range.
    pub fn contains(&self, v: i32) -> bool {
        self.min <= v && v <= self.max
    }
}

fn parse_int(s: &str) -> Option<i32> {
    let s = s.trim();
    let s = s.strip_prefix('(').and_then(|x| x.strip_suffix(')')).unwrap_or(s);
    s.trim().parse().ok()
}

/// Parses OptiFine range lists such as `0-64 70 (-32)-(-10)` (negative numbers go in
/// parentheses when used in a range). A reversed range is put back in order.
pub fn parse_ranges(value: &str) -> Result<Vec<IntRange>, String> {
    let mut out = Vec::new();
    for token in value.split_whitespace() {
        // Find the dash that separates the bounds: outside parentheses, not at the start.
        let mut depth = 0;
        let mut split = None;
        for (i, c) in token.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                '-' if depth == 0 && i > 0 => {
                    split = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let range = match split {
            Some(i) => {
                let a = parse_int(&token[..i]).ok_or_else(|| format!("bad range {token}"))?;
                let b = parse_int(&token[i + 1..]).ok_or_else(|| format!("bad range {token}"))?;
                IntRange { min: a.min(b), max: a.max(b) }
            }
            None => {
                let v = parse_int(token).ok_or_else(|| format!("bad number {token}"))?;
                IntRange { min: v, max: v }
            }
        };
        out.push(range);
    }
    Ok(out)
}

/// True if `v` is in one of the ranges (an empty list matches everything).
pub fn in_ranges(ranges: &[IntRange], v: i32) -> bool {
    ranges.is_empty() || ranges.iter().any(|r| r.contains(v))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn parses_java_properties() {
        let p = Properties::parse(
            "# comment\n! other comment\n\nmethod=ctm\nmatchBlocks = minecraft:glass \\\n    minecraft:white_stained_glass\nkey: value\nspaced value\nesc=a\\=b\\u00e9\nempty=\nmethod=random\n",
        );
        assert_eq!(p.get("method"), Some("random"), "later key wins");
        assert_eq!(p.get("matchBlocks"), Some("minecraft:glass minecraft:white_stained_glass"));
        assert_eq!(p.get("key"), Some("value"));
        assert_eq!(p.get("spaced"), Some("value"));
        assert_eq!(p.get("esc"), Some("a=bé"));
        assert_eq!(p.get("empty"), Some(""));
        assert_eq!(p.get_nonempty("empty"), None);
        assert!(!p.contains("comment"));
    }

    #[test]
    fn prefix_iteration() {
        let p = Properties::parse("ctm.46=5\nctm.17=6\nmethod=ctm_compact\n");
        let v: Vec<_> = p.with_prefix("ctm.").collect();
        assert_eq!(v, vec![("17", "6"), ("46", "5")]);
    }

    #[test]
    fn ranges() {
        let r = parse_ranges("0-64 70 (-32)-(-10) 5-3 -7").unwrap();
        assert_eq!(
            r,
            vec![
                IntRange { min: 0, max: 64 },
                IntRange { min: 70, max: 70 },
                IntRange { min: -32, max: -10 },
                IntRange { min: 3, max: 5 },
                IntRange { min: -7, max: -7 },
            ]
        );
        assert!(in_ranges(&r, -20) && !in_ranges(&r, 65) && in_ranges(&[], 1000));
        assert!(parse_ranges("abc").is_err());
    }

    #[test]
    fn lists_and_bools() {
        assert_eq!(split_list(" a  b,c\t d ").collect::<Vec<_>>(), vec!["a", "b", "c", "d"]);
        assert_eq!(parse_bool(" TRUE "), Some(true));
        assert_eq!(parse_bool("yes"), None);
    }
}
