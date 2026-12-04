//! Big-endian binary reader and writer.
//!
//! Covers the encodings used by Minecraft custom payloads and by the Java mods
//! we interoperate with:
//!
//! * fixed-size integers and floats, big-endian (Java / netty default);
//! * `bool` as one byte (`0` = false, anything else = true on read, `1` on write);
//! * Minecraft VarInt (7-bit groups, least significant first, at most 5 bytes);
//! * UUID as two big-endian `i64` (most significant first);
//! * Minecraft strings: VarInt byte length, then UTF-8;
//! * Minecraft byte arrays: VarInt length, then bytes;
//! * "Java" strings as used by Emotecraft: `i32` byte length, then UTF-8.
//!
//! The reader never panics on malformed input: every read returns a [`Result`].

use std::fmt;

/// Error raised while decoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The buffer ended before the value was complete.
    UnexpectedEof {
        /// Bytes needed.
        needed: usize,
        /// Bytes left.
        remaining: usize,
    },
    /// A VarInt used more than 5 bytes.
    VarIntTooLong,
    /// A length prefix was negative.
    NegativeLength(i32),
    /// A string or array is longer than allowed.
    TooLong {
        /// Maximum allowed.
        max: usize,
        /// Actual length.
        len: usize,
    },
    /// A string was not valid UTF-8.
    InvalidUtf8,
    /// A value is outside its valid range.
    Invalid(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnexpectedEof { needed, remaining } => {
                write!(f, "unexpected end of buffer: needed {needed} bytes, {remaining} left")
            }
            Error::VarIntTooLong => write!(f, "VarInt longer than 5 bytes"),
            Error::NegativeLength(n) => write!(f, "negative length prefix {n}"),
            Error::TooLong { max, len } => write!(f, "length {len} exceeds maximum {max}"),
            Error::InvalidUtf8 => write!(f, "invalid UTF-8"),
            Error::Invalid(what) => write!(f, "invalid value: {what}"),
        }
    }
}

impl std::error::Error for Error {}

/// Result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// A 128-bit UUID, stored as one `u128` (most significant bits first).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Uuid(pub u128);

impl Uuid {
    /// The nil UUID.
    pub const NIL: Uuid = Uuid(0);

    /// Builds a UUID from its two 64-bit halves, as Java's `new UUID(msb, lsb)`.
    pub fn from_halves(msb: i64, lsb: i64) -> Self {
        Uuid(((msb as u64 as u128) << 64) | (lsb as u64 as u128))
    }

    /// Most significant 64 bits, as Java's `getMostSignificantBits()`.
    pub fn msb(self) -> i64 {
        (self.0 >> 64) as u64 as i64
    }

    /// Least significant 64 bits, as Java's `getLeastSignificantBits()`.
    pub fn lsb(self) -> i64 {
        self.0 as u64 as i64
    }

    /// The 16 bytes, big-endian.
    pub fn to_bytes(self) -> [u8; 16] {
        self.0.to_be_bytes()
    }

    /// Parses the usual hyphenated form (`xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`) or 32 hex digits.
    pub fn parse(s: &str) -> Option<Self> {
        let hex: String = s.chars().filter(|c| *c != '-').collect();
        if hex.len() != 32 {
            return None;
        }
        u128::from_str_radix(&hex, 16).ok().map(Uuid)
    }
}

impl fmt::Display for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let v = self.0;
        write!(
            f,
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            (v >> 96) as u32,
            (v >> 80) as u16,
            (v >> 64) as u16,
            (v >> 48) as u16,
            v & 0xffff_ffff_ffff
        )
    }
}

/// Reads values from a byte slice.
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    /// Starts reading at the beginning of `buf`.
    pub fn new(buf: &'a [u8]) -> Self {
        Reader { buf, pos: 0 }
    }

    /// Bytes not read yet.
    pub fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }

    /// True when everything was read.
    pub fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    /// Current position from the start.
    pub fn position(&self) -> usize {
        self.pos
    }

    /// Takes the next `n` bytes.
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.remaining() < n {
            return Err(Error::UnexpectedEof { needed: n, remaining: self.remaining() });
        }
        let out = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }

    /// Takes everything that is left.
    pub fn rest(&mut self) -> &'a [u8] {
        let out = &self.buf[self.pos..];
        self.pos = self.buf.len();
        out
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    /// One unsigned byte.
    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }

    /// One signed byte.
    pub fn i8(&mut self) -> Result<i8> {
        Ok(self.u8()? as i8)
    }

    /// A boolean byte: zero is false, anything else true (as netty's `readBoolean`).
    pub fn bool(&mut self) -> Result<bool> {
        Ok(self.u8()? != 0)
    }

    /// Big-endian `u16`.
    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    /// Big-endian `i16`.
    pub fn i16(&mut self) -> Result<i16> {
        Ok(i16::from_be_bytes(self.array()?))
    }

    /// Big-endian `i32`.
    pub fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.array()?))
    }

    /// Big-endian `i64`.
    pub fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_be_bytes(self.array()?))
    }

    /// Big-endian IEEE 754 `f32`.
    pub fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_be_bytes(self.array()?))
    }

    /// Big-endian IEEE 754 `f64`.
    pub fn f64(&mut self) -> Result<f64> {
        Ok(f64::from_be_bytes(self.array()?))
    }

    /// UUID as two big-endian `i64`.
    pub fn uuid(&mut self) -> Result<Uuid> {
        Ok(Uuid(u128::from_be_bytes(self.array()?)))
    }

    /// Minecraft VarInt.
    pub fn varint(&mut self) -> Result<i32> {
        let mut value: u32 = 0;
        for i in 0..5 {
            let byte = self.u8()?;
            value |= u32::from(byte & 0x7f) << (7 * i);
            if byte & 0x80 == 0 {
                return Ok(value as i32);
            }
        }
        Err(Error::VarIntTooLong)
    }

    fn length(&mut self, len: i32, max: usize) -> Result<usize> {
        if len < 0 {
            return Err(Error::NegativeLength(len));
        }
        let len = len as usize;
        if len > max {
            return Err(Error::TooLong { max, len });
        }
        Ok(len)
    }

    /// Minecraft byte array: VarInt length (at most `max`), then the bytes.
    pub fn byte_array(&mut self, max: usize) -> Result<&'a [u8]> {
        let raw = self.varint()?;
        let len = self.length(raw, max)?;
        self.take(len)
    }

    /// Minecraft string: VarInt byte length, then UTF-8, at most `max_chars` characters.
    ///
    /// As Minecraft, the byte length may be up to `max_chars * 3`; the character count is
    /// measured in UTF-16 code units, like Java's `String.length()`.
    pub fn mc_string(&mut self, max_chars: usize) -> Result<String> {
        let raw = self.varint()?;
        let len = self.length(raw, max_chars.saturating_mul(3))?;
        let s = std::str::from_utf8(self.take(len)?).map_err(|_| Error::InvalidUtf8)?;
        let units = s.encode_utf16().count();
        if units > max_chars {
            return Err(Error::TooLong { max: max_chars, len: units });
        }
        Ok(s.to_owned())
    }

    /// "Java" string as written by Emotecraft: `i32` byte length, then UTF-8.
    pub fn int_string(&mut self, max_bytes: usize) -> Result<String> {
        let raw = self.i32()?;
        let len = self.length(raw, max_bytes)?;
        let s = std::str::from_utf8(self.take(len)?).map_err(|_| Error::InvalidUtf8)?;
        Ok(s.to_owned())
    }
}

/// Writes values into a growable buffer.
#[derive(Debug, Clone, Default)]
pub struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    /// An empty writer.
    pub fn new() -> Self {
        Writer::default()
    }

    /// An empty writer with room for `capacity` bytes.
    pub fn with_capacity(capacity: usize) -> Self {
        Writer { buf: Vec::with_capacity(capacity) }
    }

    /// Bytes written so far.
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    /// True if nothing was written.
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// The bytes written so far.
    pub fn as_slice(&self) -> &[u8] {
        &self.buf
    }

    /// Returns the bytes.
    pub fn into_vec(self) -> Vec<u8> {
        self.buf
    }

    /// Clears the buffer and keeps its allocation.
    pub fn clear(&mut self) {
        self.buf.clear();
    }

    /// Raw bytes.
    pub fn bytes(&mut self, b: &[u8]) -> &mut Self {
        self.buf.extend_from_slice(b);
        self
    }

    /// One unsigned byte.
    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.buf.push(v);
        self
    }

    /// One signed byte.
    pub fn i8(&mut self, v: i8) -> &mut Self {
        self.u8(v as u8)
    }

    /// A boolean byte (`1` or `0`).
    pub fn bool(&mut self, v: bool) -> &mut Self {
        self.u8(u8::from(v))
    }

    /// Big-endian `u16`.
    pub fn u16(&mut self, v: u16) -> &mut Self {
        self.bytes(&v.to_be_bytes())
    }

    /// Big-endian `i16`.
    pub fn i16(&mut self, v: i16) -> &mut Self {
        self.bytes(&v.to_be_bytes())
    }

    /// Big-endian `i32`.
    pub fn i32(&mut self, v: i32) -> &mut Self {
        self.bytes(&v.to_be_bytes())
    }

    /// Overwrites a big-endian `i32` written earlier at `pos`.
    pub fn set_i32(&mut self, pos: usize, v: i32) -> Result<()> {
        let end = pos.checked_add(4).ok_or(Error::Invalid("position overflow"))?;
        let slot = self
            .buf
            .get_mut(pos..end)
            .ok_or(Error::UnexpectedEof { needed: 4, remaining: 0 })?;
        slot.copy_from_slice(&v.to_be_bytes());
        Ok(())
    }

    /// Overwrites a byte written earlier at `pos`.
    pub fn set_u8(&mut self, pos: usize, v: u8) -> Result<()> {
        let slot = self.buf.get_mut(pos).ok_or(Error::UnexpectedEof { needed: 1, remaining: 0 })?;
        *slot = v;
        Ok(())
    }

    /// Big-endian `i64`.
    pub fn i64(&mut self, v: i64) -> &mut Self {
        self.bytes(&v.to_be_bytes())
    }

    /// Big-endian `f32`.
    pub fn f32(&mut self, v: f32) -> &mut Self {
        self.bytes(&v.to_be_bytes())
    }

    /// Big-endian `f64`.
    pub fn f64(&mut self, v: f64) -> &mut Self {
        self.bytes(&v.to_be_bytes())
    }

    /// UUID as two big-endian `i64`.
    pub fn uuid(&mut self, v: Uuid) -> &mut Self {
        self.bytes(&v.to_bytes())
    }

    /// Minecraft VarInt.
    pub fn varint(&mut self, v: i32) -> &mut Self {
        let mut value = v as u32;
        loop {
            if value & !0x7f == 0 {
                self.buf.push(value as u8);
                return self;
            }
            self.buf.push(((value & 0x7f) | 0x80) as u8);
            value >>= 7;
        }
    }

    fn checked_len(len: usize, max: usize) -> Result<i32> {
        if len > max {
            return Err(Error::TooLong { max, len });
        }
        i32::try_from(len).map_err(|_| Error::TooLong { max: i32::MAX as usize, len })
    }

    /// Minecraft byte array (VarInt length, then bytes), refusing more than `max` bytes.
    pub fn byte_array(&mut self, b: &[u8], max: usize) -> Result<&mut Self> {
        let len = Self::checked_len(b.len(), max)?;
        Ok(self.varint(len).bytes(b))
    }

    /// Minecraft string, refusing more than `max_chars` UTF-16 code units.
    pub fn mc_string(&mut self, s: &str, max_chars: usize) -> Result<&mut Self> {
        let units = s.encode_utf16().count();
        if units > max_chars {
            return Err(Error::TooLong { max: max_chars, len: units });
        }
        let len = Self::checked_len(s.len(), max_chars.saturating_mul(3))?;
        Ok(self.varint(len).bytes(s.as_bytes()))
    }

    /// "Java" string as written by Emotecraft: `i32` byte length, then UTF-8.
    pub fn int_string(&mut self, s: &str) -> Result<&mut Self> {
        let len = Self::checked_len(s.len(), i32::MAX as usize)?;
        Ok(self.i32(len).bytes(s.as_bytes()))
    }
}

/// Number of bytes a VarInt takes.
pub fn varint_len(v: i32) -> usize {
    let mut value = v as u32;
    let mut n = 1;
    while value & !0x7f != 0 {
        value >>= 7;
        n += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn varint_matches_minecraft_reference_values() {
        // Reference values from the Minecraft protocol documentation.
        let cases: &[(i32, &[u8])] = &[
            (0, &[0x00]),
            (1, &[0x01]),
            (127, &[0x7f]),
            (128, &[0x80, 0x01]),
            (255, &[0xff, 0x01]),
            (25565, &[0xdd, 0xc7, 0x01]),
            (2097151, &[0xff, 0xff, 0x7f]),
            (2147483647, &[0xff, 0xff, 0xff, 0xff, 0x07]),
            (-1, &[0xff, 0xff, 0xff, 0xff, 0x0f]),
            (-2147483648, &[0x80, 0x80, 0x80, 0x80, 0x08]),
        ];
        for (value, bytes) in cases {
            let mut w = Writer::new();
            w.varint(*value);
            assert_eq!(w.as_slice(), *bytes, "encode {value}");
            assert_eq!(varint_len(*value), bytes.len());
            assert_eq!(Reader::new(bytes).varint().unwrap(), *value, "decode {value}");
        }
    }

    #[test]
    fn varint_too_long_is_rejected() {
        let bytes = [0x80, 0x80, 0x80, 0x80, 0x80, 0x01];
        assert_eq!(Reader::new(&bytes).varint(), Err(Error::VarIntTooLong));
    }

    #[test]
    fn uuid_halves_and_display() {
        let u = Uuid::parse("123e4567-e89b-12d3-a456-426614174000").unwrap();
        assert_eq!(u.to_string(), "123e4567-e89b-12d3-a456-426614174000");
        assert_eq!(Uuid::from_halves(u.msb(), u.lsb()), u);
        let mut w = Writer::new();
        w.uuid(u);
        assert_eq!(w.as_slice()[0], 0x12);
        assert_eq!(Reader::new(w.as_slice()).uuid().unwrap(), u);
    }

    #[test]
    fn strings_round_trip_and_limits() {
        let mut w = Writer::new();
        w.mc_string("héllo", 16).unwrap();
        w.int_string("wörld").unwrap();
        let mut r = Reader::new(w.as_slice());
        assert_eq!(r.mc_string(16).unwrap(), "héllo");
        assert_eq!(r.int_string(64).unwrap(), "wörld");
        assert!(r.is_empty());

        assert!(Writer::new().mc_string("abcdef", 5).is_err());
        let mut w = Writer::new();
        w.mc_string("abcdef", 10).unwrap();
        assert!(matches!(Reader::new(w.as_slice()).mc_string(5), Err(Error::TooLong { .. })));
    }

    #[test]
    fn truncated_input_errors_instead_of_panicking() {
        assert!(matches!(Reader::new(&[0, 0, 0]).i32(), Err(Error::UnexpectedEof { .. })));
        assert!(Reader::new(&[0x05, 1, 2]).byte_array(16).is_err());
        assert_eq!(Reader::new(&[0xff, 0xff, 0xff, 0xff]).int_string(10), Err(Error::NegativeLength(-1)));
    }

    #[test]
    fn set_i32_patches_placeholder() {
        let mut w = Writer::new();
        w.u8(9).i32(0).u8(7);
        w.set_i32(1, 0x01020304).unwrap();
        assert_eq!(w.as_slice(), &[9, 1, 2, 3, 4, 7]);
        assert!(w.set_i32(4, 1).is_err());
    }
}
