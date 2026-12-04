//! Local time without dependencies: reads the system's time zone (TZif files such as
//! `/etc/localtime`) to turn the UTC clock into the player's local time.
//!
//! Supports TZif versions 1 to 4 (64-bit data when present) and the POSIX TZ rule in the
//! file's footer (`CET-1CEST,M3.5.0,M10.5.0/3`) for dates after the last listed change.
//! Rules of the `Jn` and `n` forms are not supported: the standard offset is used then.
//! On systems without TZif files (Windows), [`system_utc_offset`] answers 0 (UTC).
//!
//! Shared by the chat timestamps (`hp-chat`) and the HUD clock.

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

fn be_u32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn be_i32(b: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn be_i64(b: &[u8], at: usize) -> Option<i64> {
    Some(i64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

struct Counts {
    isut: usize,
    isstd: usize,
    leap: usize,
    time: usize,
    typ: usize,
    chr: usize,
}

fn counts(b: &[u8], at: usize) -> Option<Counts> {
    if b.get(at..at + 4)? != b"TZif" {
        return None;
    }
    let c = |i: usize| be_u32(b, at + 20 + 4 * i).map(|v| v as usize);
    Some(Counts { isut: c(0)?, isstd: c(1)?, leap: c(2)?, time: c(3)?, typ: c(4)?, chr: c(5)? })
}

fn block_len(c: &Counts, time_size: usize) -> usize {
    c.time * time_size + c.time + c.typ * 6 + c.chr + c.leap * (time_size + 4) + c.isstd + c.isut
}

/// UTC offset in seconds at Unix time `t`, from the bytes of a TZif file.
pub fn utc_offset_at(tzif: &[u8], t: i64) -> Option<i32> {
    let v1 = counts(tzif, 0)?;
    let version = *tzif.get(4)?;
    let (c, data, time_size) = if version >= b'2' {
        let second = 44 + block_len(&v1, 4);
        (counts(tzif, second)?, second + 44, 8)
    } else {
        (v1, 44, 4)
    };
    if c.typ == 0 {
        return None;
    }
    let read_time = |i: usize| -> Option<i64> {
        let at = data + i * time_size;
        if time_size == 8 { be_i64(tzif, at) } else { be_i32(tzif, at).map(i64::from) }
    };
    let idx_base = data + c.time * time_size;
    let types_base = idx_base + c.time;
    let utoff = |ty: usize| -> Option<i32> {
        if ty >= c.typ {
            return None;
        }
        be_i32(tzif, types_base + ty * 6)
    };

    if c.time == 0 || t < read_time(0)? {
        // Before the first change: the first type (RFC 8536 3.2).
        return footer_offset(tzif, data + block_len(&c, time_size), t).or_else(|| utoff(0));
    }
    // Last change at or before t (binary search on sorted times).
    let (mut lo, mut hi) = (0usize, c.time);
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if read_time(mid)? <= t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    if lo == c.time - 1 && version >= b'2' {
        if let Some(off) = footer_offset(tzif, data + block_len(&c, time_size), t) {
            return Some(off);
        }
    }
    utoff(*tzif.get(idx_base + lo)? as usize)
}

fn footer_offset(tzif: &[u8], at: usize, t: i64) -> Option<i32> {
    let rest = tzif.get(at..)?;
    let s = std::str::from_utf8(rest).ok()?;
    let rule = s.strip_prefix('\n')?.split('\n').next()?;
    if rule.is_empty() {
        return None;
    }
    PosixTz::parse(rule)?.offset_at(t)
}

/// A POSIX TZ rule such as `CET-1CEST,M3.5.0,M10.5.0/3`.
#[derive(Debug, Clone, PartialEq)]
struct PosixTz {
    std_off: i32,
    dst: Option<(i32, Rule, Rule)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rule {
    month: u32,
    week: u32,
    weekday: u32,
    time: i32,
}

fn parse_name(s: &str) -> Option<&str> {
    if let Some(rest) = s.strip_prefix('<') {
        let end = rest.find('>')?;
        return Some(&rest[end + 1..]);
    }
    let n = s.chars().take_while(|c| c.is_ascii_alphabetic()).count();
    if n < 3 {
        return None;
    }
    Some(&s[n..])
}

/// `[+-]hh[:mm[:ss]]` in seconds, and the rest.
fn parse_hms(s: &str) -> Option<(i32, &str)> {
    let (sign, s) = match s.as_bytes().first()? {
        b'-' => (-1, &s[1..]),
        b'+' => (1, &s[1..]),
        _ => (1, s),
    };
    let end = s.find(|c: char| !(c.is_ascii_digit() || c == ':')).unwrap_or(s.len());
    let mut parts = s[..end].split(':');
    let h: i32 = parts.next()?.parse().ok()?;
    let m: i32 = parts.next().map_or(Ok(0), str::parse).ok()?;
    let sec: i32 = parts.next().map_or(Ok(0), str::parse).ok()?;
    Some((sign * (h * 3600 + m * 60 + sec), &s[end..]))
}

fn parse_rule(s: &str) -> Option<(Rule, &str)> {
    let s = s.strip_prefix('M')?;
    let end = s.find([',', '/']).unwrap_or(s.len());
    let mut it = s[..end].split('.');
    let month: u32 = it.next()?.parse().ok()?;
    let week: u32 = it.next()?.parse().ok()?;
    let weekday: u32 = it.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=5).contains(&week) || weekday > 6 {
        return None;
    }
    let mut rest = &s[end..];
    let mut time = 7200;
    if let Some(r) = rest.strip_prefix('/') {
        let (t, r2) = parse_hms(r)?;
        time = t;
        rest = r2;
    }
    Some((Rule { month, week, weekday, time }, rest))
}

impl PosixTz {
    fn parse(s: &str) -> Option<Self> {
        let rest = parse_name(s)?;
        let (std_west, rest) = parse_hms(rest)?;
        let std_off = -std_west;
        if rest.is_empty() {
            return Some(PosixTz { std_off, dst: None });
        }
        let rest = parse_name(rest)?;
        let (dst_off, rest) = if rest.starts_with(',') || rest.is_empty() {
            (std_off + 3600, rest)
        } else {
            let (w, r) = parse_hms(rest)?;
            (-w, r)
        };
        let Some(rest) = rest.strip_prefix(',') else {
            // DST name without rules: no usable rule, keep standard time.
            return Some(PosixTz { std_off, dst: None });
        };
        let Some((start, rest)) = parse_rule(rest) else {
            return Some(PosixTz { std_off, dst: None });
        };
        let rest = rest.strip_prefix(',')?;
        let (end, _) = parse_rule(rest)?;
        Some(PosixTz { std_off, dst: Some((dst_off, start, end)) })
    }

    fn offset_at(&self, t: i64) -> Option<i32> {
        let Some((dst_off, start, end)) = self.dst else { return Some(self.std_off) };
        let year = civil_from_days((t + i64::from(self.std_off)).div_euclid(86_400)).0;
        // Start is given in standard local time, end in daylight local time.
        let s = rule_local_seconds(year, start) - i64::from(self.std_off);
        let e = rule_local_seconds(year, end) - i64::from(dst_off);
        let in_dst = if s < e { t >= s && t < e } else { t >= s || t < e };
        Some(if in_dst { dst_off } else { self.std_off })
    }
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(m);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Civil date (year, month, day) of a day count since 1970-01-01.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

/// Local seconds since the epoch (local midnight-based) of a rule's moment in `year`.
fn rule_local_seconds(year: i64, r: Rule) -> i64 {
    let first = days_from_civil(year, r.month, 1);
    let first_wday = (first + 4).rem_euclid(7) as u32; // 1970-01-01 was a Thursday
    let mut day = 1 + (r.weekday + 7 - first_wday) % 7 + (r.week - 1) * 7;
    while day > days_in_month(year, r.month) {
        day -= 7;
    }
    days_from_civil(year, r.month, day) * 86_400 + i64::from(r.time)
}

/// The system's UTC offset at Unix time `t`, in seconds. Reads `$TZ` (a path, `:path`, or a
/// zone name under `/usr/share/zoneinfo`) or `/etc/localtime`; 0 when nothing can be read.
pub fn system_utc_offset(t: i64) -> i32 {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(tz) = std::env::var("TZ") {
        let tz = tz.strip_prefix(':').unwrap_or(&tz).to_owned();
        if !tz.is_empty() {
            if tz.starts_with('/') {
                candidates.push(tz.into());
            } else if !tz.contains("..") {
                candidates.push(std::path::Path::new("/usr/share/zoneinfo").join(&tz));
            }
        }
    }
    candidates.push("/etc/localtime".into());
    for path in candidates {
        if let Ok(bytes) = std::fs::read(&path) {
            if let Some(off) = utc_offset_at(&bytes, t) {
                return off;
            }
        }
    }
    0
}

/// Local time of day at Unix time `t` with a UTC offset in seconds.
pub fn local_time(t: i64, offset: i32) -> LocalTime {
    let s = (t + i64::from(offset)).rem_euclid(86_400);
    LocalTime { hour: (s / 3600) as u8, minute: (s / 60 % 60) as u8, second: (s % 60) as u8 }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn unix(y: i64, m: u32, d: u32, h: i64) -> i64 {
        days_from_civil(y, m, d) * 86_400 + h * 3600
    }

    #[test]
    fn calendar_round_trip() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(days_from_civil(2026, 12, 4)), (2026, 12, 4));
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), (2024, 2, 29));
    }

    #[test]
    fn posix_rule_paris() {
        let tz = PosixTz::parse("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
        assert_eq!(tz.offset_at(unix(2045, 1, 15, 12)), Some(3600));
        assert_eq!(tz.offset_at(unix(2045, 7, 1, 12)), Some(7200));
        // 2045: last Sunday of March is the 26th, change at 01:00 UTC.
        assert_eq!(tz.offset_at(unix(2045, 3, 26, 0)), Some(3600));
        assert_eq!(tz.offset_at(unix(2045, 3, 26, 1)), Some(7200));
        let south = PosixTz::parse("<-03>3<-02>,M10.1.0/0,M2.3.0/0").unwrap();
        assert_eq!(south.offset_at(unix(2045, 1, 1, 12)), Some(-7200));
        assert_eq!(south.offset_at(unix(2045, 6, 1, 12)), Some(-10800));
        assert_eq!(PosixTz::parse("UTC0").unwrap().offset_at(0), Some(0));
    }

    #[test]
    fn real_tzif_files_when_available() {
        if let Ok(paris) = std::fs::read("/usr/share/zoneinfo/Europe/Paris") {
            assert_eq!(utc_offset_at(&paris, unix(2026, 12, 4, 20)), Some(3600));
            assert_eq!(utc_offset_at(&paris, unix(2026, 7, 1, 12)), Some(7200));
            assert_eq!(utc_offset_at(&paris, unix(2060, 7, 1, 12)), Some(7200), "footer rule");
            assert_eq!(utc_offset_at(&paris, unix(2060, 12, 1, 12)), Some(3600));
        }
        if let Ok(utc) = std::fs::read("/usr/share/zoneinfo/Etc/UTC") {
            assert_eq!(utc_offset_at(&utc, unix(2026, 7, 1, 12)), Some(0));
        }
        assert_eq!(utc_offset_at(b"not a tzif", 0), None);
    }

    #[test]
    fn local_time_with_offset() {
        let t = unix(2026, 12, 4, 20) + 4 * 60;
        let lt = local_time(t, 3600);
        assert_eq!((lt.hour, lt.minute), (21, 4));
        assert_eq!(local_time(unix(2026, 1, 1, 0), -3600).hour, 23);
    }
}
