//! Independent implementation of the Simple Voice Chat network protocol.
//!
//! Written from the protocol description in `research/PROTOCOLES.md` (no code taken from
//! Simple Voice Chat, which is "All Rights Reserved"). It targets compatibility version
//! [`COMPATIBILITY_VERSION`] (Simple Voice Chat 2.7.x for Minecraft 26.3).
//!
//! Layers:
//! * [`tcp`]: payloads of the `voicechat:*` Minecraft custom payload channels;
//! * [`udp`]: the voice packets and their encrypted datagram envelope;
//! * [`crypto`]: AES-128-GCM with the per-connection secret;
//! * [`client`]: the client side of the UDP handshake and keep-alive;
//! * [`server`]: the server side (nonce issuing and connection validation).
//!
//! Nothing here touches the network or the game: callers feed bytes in and send bytes out.

pub mod client;
pub mod crypto;
pub mod server;
pub mod tcp;
pub mod udp;

use std::fmt;

pub use hp_netbuf::Uuid;

/// Protocol compatibility version sent in `voicechat:request_secret`.
pub const COMPATIBILITY_VERSION: i32 = 21;
/// Default UDP port of the voice server.
pub const DEFAULT_PORT: u16 = 24454;
/// Audio sample rate, in Hz.
pub const SAMPLE_RATE: u32 = 48_000;
/// Samples per 20 ms frame.
pub const FRAME_SIZE: usize = (SAMPLE_RATE as usize / 1000) * 20;
/// Largest Opus frame accepted in a sound packet, in bytes.
pub const MAX_OPUS_PAYLOAD_SIZE: usize = 1275;
/// Smallest MTU a server may announce.
pub const MIN_MTU_SIZE: i32 = 512;
/// Largest MTU a server may announce.
pub const MAX_MTU_SIZE: i32 = 2048;
/// Default proximity distance, in blocks.
pub const DEFAULT_DISTANCE: f64 = 48.0;
/// Default whisper distance, in blocks.
pub const DEFAULT_WHISPER_DISTANCE: f64 = 24.0;
/// Default keep-alive interval, in milliseconds.
pub const DEFAULT_KEEP_ALIVE_MS: i32 = 1000;
/// Longest group name, in characters.
pub const MAX_GROUP_NAME_LENGTH: usize = 24;
/// Longest group password accepted when joining.
pub const MAX_GROUP_PASSWORD_LENGTH: usize = 256;
/// Longest group password accepted when creating a group.
pub const MAX_CREATE_GROUP_PASSWORD_LENGTH: usize = 24;

/// Errors of this crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Malformed bytes.
    Decode(hp_netbuf::Error),
    /// A datagram did not start with the magic byte.
    BadMagic(u8),
    /// Encryption or decryption failed (wrong key, tampered or truncated data).
    Crypto,
    /// Unknown UDP packet type.
    UnknownPacketType(u8),
    /// Unknown codec index in `voicechat:secret`.
    UnknownCodec(u8),
    /// The channel is not a known `voicechat:` channel.
    UnknownChannel(String),
    /// A value cannot be encoded (too long, out of range).
    Encode(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Decode(e) => write!(f, "decode error: {e}"),
            Error::BadMagic(b) => write!(f, "bad magic byte 0x{b:02x}"),
            Error::Crypto => write!(f, "encryption or decryption failed"),
            Error::UnknownPacketType(t) => write!(f, "unknown voice packet type 0x{t:02x}"),
            Error::UnknownCodec(c) => write!(f, "unknown codec index {c}"),
            Error::UnknownChannel(c) => write!(f, "unknown channel {c}"),
            Error::Encode(what) => write!(f, "cannot encode: {what}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<hp_netbuf::Error> for Error {
    fn from(e: hp_netbuf::Error) -> Self {
        Error::Decode(e)
    }
}

/// Result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// Encode-side helper: turns a length error from the writer into [`Error::Encode`].
pub(crate) fn enc<T>(r: hp_netbuf::Result<T>, what: &'static str) -> Result<T> {
    r.map_err(|_| Error::Encode(what))
}
