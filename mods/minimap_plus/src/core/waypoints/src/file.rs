//! The waypoint file: a small TOML subset, read and written without dependencies.
//!
//! ```toml
//! format = 1
//! next_id = 3
//!
//! [[waypoint]]
//! id = 1
//! name = "Base"
//! x = 10
//! y = 64
//! z = -5
//! dimension = "minecraft:overworld"
//! color = 0x55FF55
//! ```
//!
//! Values are strings (with `\"`, `\\`, `\n`, `\t` and `\uXXXX` escapes), integers (decimal or
//! `0x` hex), and `true`/`false`; `#` starts a comment. Unknown keys are ignored, so a newer
//! file still opens.

/// One value of the file.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A quoted string.
    Str(String),
    /// An integer.
    Int(i64),
    /// `true` or `false`.
    Bool(bool),
}

/// The file's top-level keys and its `[[waypoint]]` tables, in order.
#[derive(Debug, Default)]
pub struct Document {
    /// Keys before the first table.
    pub top: Vec<(String, Value)>,
    /// Each `[[waypoint]]` table's keys.
    pub tables: Vec<Vec<(String, Value)>>,
}

/// Finds `key` among `pairs`.
pub fn get<'a>(pairs: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn parse_string(s: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((out, &s[i + 1..])),
            '\\' => {
                let (_, e) = chars.next()?;
                match e {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'u' => {
                        let hex: String = (0..4).filter_map(|_| chars.next().map(|(_, h)| h)).collect();
                        out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                    }
                    _ => return None,
                }
            }
            _ => out.push(c),
        }
    }
    None
}

/// The value at the start of `s` (after `=`); what follows may only be a comment.
fn parse_value(s: &str) -> Option<Value> {
    let s = s.trim_start();
    let (value, rest) = if let Some(quoted) = s.strip_prefix('"') {
        let (text, rest) = parse_string(quoted)?;
        (Value::Str(text), rest)
    } else {
        let end = s.find(|c: char| c.is_whitespace() || c == '#').unwrap_or(s.len());
        let (word, rest) = s.split_at(end);
        let word = word.replace('_', "");
        let value = match word.as_str() {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            w => {
                let (neg, digits) = w.strip_prefix('-').map_or((false, w), |d| (true, d));
                let n = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
                    Some(hex) => i64::from_str_radix(hex, 16).ok()?,
                    None => digits.strip_prefix('+').unwrap_or(digits).parse::<i64>().ok()?,
                };
                Value::Int(if neg { -n } else { n })
            }
        };
        (value, rest)
    };
    let rest = rest.trim_start();
    (rest.is_empty() || rest.starts_with('#')).then_some(value)
}

/// Reads a file; `Err` names the first line it cannot read.
pub fn parse(text: &str) -> Result<Document, String> {
    let mut doc = Document::default();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with("[[") {
            let name = line.trim_start_matches("[[").split("]]").next().unwrap_or("").trim();
            if name != "waypoint" {
                return Err(format!("line {}: unknown table [[{name}]]", n + 1));
            }
            doc.tables.push(Vec::new());
            continue;
        }
        let bad = || format!("line {}: cannot read `{line}`", n + 1);
        let (key, value) = line.split_once('=').ok_or_else(bad)?;
        let key = key.trim().trim_matches('"').to_owned();
        let value = parse_value(value).ok_or_else(bad)?;
        match doc.tables.last_mut() {
            Some(table) => table.push((key, value)),
            None => doc.top.push((key, value)),
        }
    }
    Ok(doc)
}

/// A TOML string literal for `s`.
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn reads_values_comments_and_tables() {
        let doc = parse(
            "format = 1 # version\nnext_id = 3\n\n[[waypoint]]\nname = \"Mine \\\"deep\\\" \\u00e9\"\ncolor = 0x55FF55\nx = -12\nvisible = false\n",
        )
        .unwrap();
        assert_eq!(get(&doc.top, "format"), Some(&Value::Int(1)));
        let t = &doc.tables[0];
        assert_eq!(get(t, "name"), Some(&Value::Str("Mine \"deep\" é".into())));
        assert_eq!(get(t, "color"), Some(&Value::Int(0x55FF55)));
        assert_eq!(get(t, "x"), Some(&Value::Int(-12)));
        assert_eq!(get(t, "visible"), Some(&Value::Bool(false)));
    }

    #[test]
    fn refuses_what_it_cannot_read() {
        assert!(parse("not = [valid").is_err());
        assert!(parse("name = \"open").is_err());
        assert!(parse("just words").is_err());
        assert!(parse("[[other]]").is_err());
        assert!(parse("x = 1 2").is_err());
    }

    #[test]
    fn quoting_round_trips() {
        for s in ["plain", "with \"quotes\" and \\", "tab\tand\nline", "é ü 漢"] {
            let doc = parse(&format!("k = {}", quote(s))).unwrap();
            assert_eq!(get(&doc.top, "k"), Some(&Value::Str(s.into())));
        }
    }
}
