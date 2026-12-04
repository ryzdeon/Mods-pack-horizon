//! Emotecraft network packets (networking version 8).
//!
//! Emotecraft is GPL-3.0; this is an independent implementation of its wire format,
//! written from `research/PROTOCOLES.md`, so a Horizon client or server can exchange emotes
//! with Java players who use Emotecraft.
//!
//! A message on `emotecraft:emote` is:
//! `i32` networking version, `u8` purpose ([`PacketTask`]), `u8` sub-packet count, then for
//! each sub-packet `u8` id, `u8` version, `i32` body size and the body. Everything is
//! big-endian.
//!
//! The animation itself (sub-packets [`sub::NEW_ANIMATION`] and [`sub::LEGACY_ANIMATION`])
//! uses PlayerAnimationLibrary's binary format. This crate keeps it as opaque bytes: a server
//! can relay it untouched, and the client-side decoder is a separate piece of work.

use std::collections::BTreeMap;
use std::fmt;

use hp_netbuf::{Reader, Uuid, Writer};

/// Highest networking version understood (the first `i32` of a message).
pub const NETWORKING_VERSION: u8 = 8;
/// Main channel, both directions.
pub const CHANNEL_EMOTE: &str = "emotecraft:emote";
/// Wrapper channel for large blobs; its content is handled as `emotecraft:emote`.
pub const CHANNEL_STREAM: &str = "emotecraft:stream";
/// Largest message, in bytes (1 MiB).
pub const MAX_PACKET_SIZE: usize = 1_048_576;

/// Sub-packet ids (and config keys of the discovery table).
pub mod sub {
    /// Animation in the legacy (PlayerAnimator) format: `i32` tick, then the animation.
    pub const LEGACY_ANIMATION: u8 = 0x00;
    /// Player the message is about: UUID, then (version ≥ 1) a "forced" byte.
    pub const PLAYER_DATA: u8 = 0x01;
    /// Sound of the emote (version 3: Opus; version 2: `.nbs` file). Also the NBS config key.
    pub const SONG: u8 = 0x03;
    /// Emotes to remove (to client only).
    pub const REMOVE_EMOTES: u8 = 0x05;
    /// Discovery table: supported sub-packet versions and options.
    pub const DISCOVERY: u8 = 0x08;
    /// UUID of the emote to stop.
    pub const STOP: u8 = 0x0A;
    /// Name, description, author, folder, badges (to client only).
    pub const HEADER: u8 = 0x11;
    /// Emote icon (to client only, files only).
    pub const ICON: u8 = 0x12;
    /// Config key: the server tracks who is playing which emote. If 0, clients repeat their
    /// running emotes when a new player appears.
    pub const SERVER_TRACK_EMOTE_PLAY: u8 = 0x80;
    /// Animation in PlayerAnimationLibrary's format: `f32` tick, then the animation.
    pub const NEW_ANIMATION: u8 = 0x99;
}

/// Purpose of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PacketTask {
    /// Invalid; ignored.
    Unknown,
    /// Play an emote.
    Stream,
    /// Remove emotes.
    Remove,
    /// Exchange versions and options.
    Config,
    /// Stop an emote.
    Stop,
    /// Stored in a `.emotecraft` file, never sent.
    File,
}

impl PacketTask {
    /// Byte on the wire.
    pub fn id(self) -> u8 {
        match self {
            PacketTask::Unknown => 0,
            PacketTask::Stream => 1,
            PacketTask::Remove => 2,
            PacketTask::Config => 8,
            PacketTask::Stop => 10,
            PacketTask::File => 0x10,
        }
    }

    /// From the byte on the wire; unknown values give [`PacketTask::Unknown`].
    pub fn from_id(id: u8) -> Self {
        match id {
            1 => PacketTask::Stream,
            2 => PacketTask::Remove,
            8 => PacketTask::Config,
            10 => PacketTask::Stop,
            0x10 => PacketTask::File,
            _ => PacketTask::Unknown,
        }
    }

    /// The message concerns a specific player.
    pub fn is_player_bound(self) -> bool {
        matches!(self, PacketTask::Stream | PacketTask::Stop)
    }
}

/// Errors of this crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Malformed bytes.
    Decode(hp_netbuf::Error),
    /// The message announces a networking version above [`NETWORKING_VERSION`].
    NewerVersion(i32),
    /// The message is too short to hold its header.
    TruncatedHeader,
    /// A sub-packet size is negative or larger than what is left.
    BadSubPacketSize(i32),
    /// The message is larger than [`MAX_PACKET_SIZE`] or has more than 255 sub-packets.
    TooLarge,
    /// A required sub-packet is missing.
    Missing(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Decode(e) => write!(f, "decode error: {e}"),
            Error::NewerVersion(v) => write!(f, "cannot read networking version {v}"),
            Error::TruncatedHeader => write!(f, "message or sub-packet header truncated"),
            Error::BadSubPacketSize(s) => write!(f, "invalid sub-packet size {s}"),
            Error::TooLarge => write!(f, "message too large"),
            Error::Missing(what) => write!(f, "missing {what}"),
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

/// One sub-packet, body kept as bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubPacket {
    /// Sub-packet id (see [`sub`]).
    pub id: u8,
    /// Sub-packet version.
    pub version: u8,
    /// Body.
    pub body: Vec<u8>,
}

/// A whole message, with sub-packets kept as bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmotePacket {
    /// Networking version written in the header.
    pub version: i32,
    /// Purpose byte as received (kept even if unknown).
    pub task_id: u8,
    /// Sub-packets, in order.
    pub subs: Vec<SubPacket>,
}

impl EmotePacket {
    /// An empty message.
    pub fn new(task: PacketTask) -> Self {
        EmotePacket { version: i32::from(NETWORKING_VERSION), task_id: task.id(), subs: Vec::new() }
    }

    /// Purpose.
    pub fn task(&self) -> PacketTask {
        PacketTask::from_id(self.task_id)
    }

    /// First sub-packet with this id.
    pub fn get(&self, id: u8) -> Option<&SubPacket> {
        self.subs.iter().find(|s| s.id == id)
    }

    /// Adds or replaces the sub-packet with this id.
    pub fn set(&mut self, sub: SubPacket) {
        match self.subs.iter_mut().find(|s| s.id == sub.id) {
            Some(slot) => *slot = sub,
            None => self.subs.push(sub),
        }
    }

    /// Removes the sub-packet with this id.
    pub fn remove(&mut self, id: u8) {
        self.subs.retain(|s| s.id != id);
    }

    /// Parses a message.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_PACKET_SIZE {
            return Err(Error::TooLarge);
        }
        if bytes.len() < 6 {
            return Err(Error::TruncatedHeader);
        }
        let mut r = Reader::new(bytes);
        let version = r.i32()?;
        if version > i32::from(NETWORKING_VERSION) {
            return Err(Error::NewerVersion(version));
        }
        let task_id = r.u8()?;
        let count = r.u8()?;
        let mut subs = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            if r.remaining() < 6 {
                return Err(Error::TruncatedHeader);
            }
            let id = r.u8()?;
            let ver = r.u8()?;
            let size = r.i32()?;
            if size < 0 || size as usize > r.remaining() {
                return Err(Error::BadSubPacketSize(size));
            }
            subs.push(SubPacket { id, version: ver, body: r.take(size as usize)?.to_vec() });
        }
        Ok(EmotePacket { version, task_id, subs })
    }

    /// Serializes the message.
    pub fn encode(&self) -> Result<Vec<u8>> {
        let count = u8::try_from(self.subs.len()).map_err(|_| Error::TooLarge)?;
        let mut w = Writer::with_capacity(6 + self.subs.iter().map(|s| 6 + s.body.len()).sum::<usize>());
        w.i32(self.version).u8(self.task_id).u8(count);
        for s in &self.subs {
            let size = i32::try_from(s.body.len()).map_err(|_| Error::TooLarge)?;
            w.u8(s.id).u8(s.version).i32(size).bytes(&s.body);
        }
        if w.len() > MAX_PACKET_SIZE {
            return Err(Error::TooLarge);
        }
        Ok(w.into_vec())
    }
}

/// Versions table exchanged in [`PacketTask::Config`] messages: sub-packet id (or config key)
/// to version (or option value).
pub type Versions = BTreeMap<u8, u8>;

/// Discovery sub-packet ([`sub::DISCOVERY`]): `i32` count, then (`u8` id, `u8` version) pairs.
pub fn encode_discovery(versions: &Versions) -> SubPacket {
    let mut w = Writer::new();
    // At most 256 keys: always fits in an i32.
    w.i32(versions.len() as i32);
    for (k, v) in versions {
        w.u8(*k).u8(*v);
    }
    SubPacket { id: sub::DISCOVERY, version: NETWORKING_VERSION, body: w.into_vec() }
}

/// Reads a discovery sub-packet.
pub fn decode_discovery(s: &SubPacket) -> Result<Versions> {
    let mut r = Reader::new(&s.body);
    let n = r.i32()?;
    if n < 0 {
        return Err(Error::Decode(hp_netbuf::Error::NegativeLength(n)));
    }
    let mut out = Versions::new();
    for _ in 0..n {
        let k = r.u8()?;
        let v = r.u8()?;
        out.insert(k, v);
    }
    Ok(out)
}

/// The player a message is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerData {
    /// Player UUID.
    pub player: Uuid,
    /// The emote was forced on the player (sub-packet version ≥ 1).
    pub forced: bool,
}

/// Encodes [`sub::PLAYER_DATA`] at `version` (0 or 1).
pub fn encode_player_data(p: PlayerData, version: u8) -> SubPacket {
    let mut w = Writer::new();
    w.uuid(p.player);
    if version >= 1 {
        w.bool(p.forced);
    }
    SubPacket { id: sub::PLAYER_DATA, version, body: w.into_vec() }
}

/// Reads [`sub::PLAYER_DATA`].
pub fn decode_player_data(s: &SubPacket) -> Result<PlayerData> {
    let mut r = Reader::new(&s.body);
    let player = r.uuid()?;
    let forced = if s.version >= 1 { r.bool()? } else { false };
    Ok(PlayerData { player, forced })
}

/// Encodes [`sub::STOP`].
pub fn encode_stop(emote: Uuid) -> SubPacket {
    let mut w = Writer::new();
    w.uuid(emote);
    SubPacket { id: sub::STOP, version: 1, body: w.into_vec() }
}

/// Reads [`sub::STOP`].
pub fn decode_stop(s: &SubPacket) -> Result<Uuid> {
    Ok(Reader::new(&s.body).uuid()?)
}

/// Emote description ([`sub::HEADER`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Header {
    /// Name (a Minecraft text component as JSON, or plain text).
    pub name: String,
    /// Description.
    pub description: String,
    /// Author.
    pub author: String,
    /// Folder (version ≥ 2).
    pub folder: String,
    /// Badges (version ≥ 2).
    pub badges: Vec<String>,
}

/// Longest string accepted in a header field, in bytes (the reference has no limit; this
/// guards against absurd allocations while staying far above real emotes).
pub const MAX_HEADER_STRING: usize = 65_536;

/// Encodes [`sub::HEADER`] at `version` (1 or 2).
pub fn encode_header(h: &Header, version: u8) -> Result<SubPacket> {
    let mut w = Writer::new();
    for s in [&h.name, &h.description, &h.author] {
        w.int_string(s)?;
    }
    if version >= 2 {
        w.int_string(&h.folder)?;
        w.i32(i32::try_from(h.badges.len()).map_err(|_| Error::TooLarge)?);
        for b in &h.badges {
            w.int_string(b)?;
        }
    }
    Ok(SubPacket { id: sub::HEADER, version, body: w.into_vec() })
}

/// Reads [`sub::HEADER`].
pub fn decode_header(s: &SubPacket) -> Result<Header> {
    let mut r = Reader::new(&s.body);
    let mut h = Header {
        name: r.int_string(MAX_HEADER_STRING)?,
        description: r.int_string(MAX_HEADER_STRING)?,
        author: r.int_string(MAX_HEADER_STRING)?,
        ..Default::default()
    };
    if s.version >= 2 {
        h.folder = r.int_string(MAX_HEADER_STRING)?;
        let n = r.i32()?;
        if n < 0 {
            return Err(Error::Decode(hp_netbuf::Error::NegativeLength(n)));
        }
        for _ in 0..n {
            h.badges.push(r.int_string(MAX_HEADER_STRING)?);
        }
    }
    Ok(h)
}

/// Reads [`sub::ICON`]: `i32` size, then the image bytes (empty if size ≤ 0).
pub fn decode_icon(s: &SubPacket) -> Result<Vec<u8>> {
    let mut r = Reader::new(&s.body);
    let n = r.i32()?;
    if n <= 0 {
        return Ok(Vec::new());
    }
    Ok(r.take(n as usize)?.to_vec())
}

/// Encodes [`sub::ICON`].
pub fn encode_icon(image: &[u8]) -> Result<SubPacket> {
    let mut w = Writer::new();
    w.i32(i32::try_from(image.len()).map_err(|_| Error::TooLarge)?).bytes(image);
    Ok(SubPacket { id: sub::ICON, version: 0x12, body: w.into_vec() })
}

/// An animation kept in its wire form.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimationBlob {
    /// [`sub::NEW_ANIMATION`] or [`sub::LEGACY_ANIMATION`].
    pub format: u8,
    /// Format version (the sub-packet version).
    pub version: u8,
    /// Starting tick.
    pub tick: f32,
    /// Encoded animation, without the tick.
    pub data: Vec<u8>,
}

/// Reads the animation of a message, preferring the new format.
pub fn decode_animation(p: &EmotePacket) -> Result<Option<AnimationBlob>> {
    if let Some(s) = p.get(sub::NEW_ANIMATION) {
        let mut r = Reader::new(&s.body);
        let tick = r.f32()?;
        return Ok(Some(AnimationBlob { format: sub::NEW_ANIMATION, version: s.version, tick, data: r.rest().to_vec() }));
    }
    if let Some(s) = p.get(sub::LEGACY_ANIMATION) {
        let mut r = Reader::new(&s.body);
        let tick = r.i32()? as f32;
        return Ok(Some(AnimationBlob {
            format: sub::LEGACY_ANIMATION,
            version: s.version,
            tick,
            data: r.rest().to_vec(),
        }));
    }
    Ok(None)
}

/// Encodes an animation sub-packet.
pub fn encode_animation(a: &AnimationBlob) -> SubPacket {
    let mut w = Writer::with_capacity(4 + a.data.len());
    if a.format == sub::LEGACY_ANIMATION {
        w.i32(a.tick as i32);
    } else {
        w.f32(a.tick);
    }
    w.bytes(&a.data);
    SubPacket { id: a.format, version: a.version, body: w.into_vec() }
}

/// Builds a [`PacketTask::Config`] message announcing `versions`.
pub fn config_message(versions: &Versions) -> EmotePacket {
    let mut p = EmotePacket::new(PacketTask::Config);
    p.version = i32::from(versions.get(&sub::DISCOVERY).copied().unwrap_or(NETWORKING_VERSION));
    p.subs.push(encode_discovery(versions));
    p
}

/// Builds a [`PacketTask::Stop`] message.
pub fn stop_message(emote: Uuid, player: Option<PlayerData>) -> EmotePacket {
    let mut p = EmotePacket::new(PacketTask::Stop);
    if let Some(pd) = player {
        p.subs.push(encode_player_data(pd, 1));
    }
    p.subs.push(encode_stop(emote));
    p
}

/// Server-side relay of a message from `sender` to another player whose discovery table
/// is `peer`. The animation is forwarded untouched; returns `None` when the peer cannot
/// read it (it announced a lower version of that format, or not the format at all).
///
/// Sub-packets meant for the server only are dropped, the player sub-packet is replaced by
/// `sender`, and sub-packet versions the peer does not know are left out.
pub fn relay_to_peer(message: &EmotePacket, sender: Uuid, forced: bool, peer: &Versions) -> Option<EmotePacket> {
    let task = message.task();
    if !task.is_player_bound() {
        return None;
    }
    let mut out = EmotePacket::new(task);
    out.version = i32::from(peer.get(&sub::DISCOVERY).copied().unwrap_or(NETWORKING_VERSION));
    let pd_version = peer.get(&sub::PLAYER_DATA).copied().unwrap_or(0).min(1);
    out.subs.push(encode_player_data(PlayerData { player: sender, forced }, pd_version));
    for s in &message.subs {
        match s.id {
            sub::PLAYER_DATA | sub::DISCOVERY => {}
            sub::NEW_ANIMATION | sub::LEGACY_ANIMATION => {
                let peer_version = peer.get(&s.id).copied()?;
                if peer_version < s.version {
                    return None;
                }
                out.subs.push(s.clone());
            }
            _ => {
                if let Some(v) = peer.get(&s.id) {
                    if *v >= s.version {
                        out.subs.push(s.clone());
                    }
                }
            }
        }
    }
    if task == PacketTask::Stream
        && out.get(sub::NEW_ANIMATION).is_none()
        && out.get(sub::LEGACY_ANIMATION).is_none()
    {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn container_layout_and_round_trip() {
        let mut p = EmotePacket::new(PacketTask::Stop);
        p.subs.push(encode_stop(Uuid(0x0102)));
        let bytes = p.encode().unwrap();
        assert_eq!(&bytes[..6], &[0, 0, 0, 8, 10, 1]);
        assert_eq!(&bytes[6..12], &[0x0a, 1, 0, 0, 0, 16]);
        assert_eq!(EmotePacket::decode(&bytes).unwrap(), p);
        assert_eq!(decode_stop(p.get(sub::STOP).unwrap()).unwrap(), Uuid(0x0102));
    }

    #[test]
    fn rejects_newer_version_and_bad_sizes() {
        assert_eq!(EmotePacket::decode(&[0, 0, 0, 9, 1, 0]), Err(Error::NewerVersion(9)));
        assert_eq!(EmotePacket::decode(&[0, 0, 0, 8, 1]), Err(Error::TruncatedHeader));
        assert_eq!(EmotePacket::decode(&[0, 0, 0, 8, 1, 1, 0x0a, 1, 0, 0, 0, 99]), Err(Error::BadSubPacketSize(99)));
        assert_eq!(
            EmotePacket::decode(&[0, 0, 0, 8, 1, 1, 0x0a, 1, 0xff, 0xff, 0xff, 0xff]),
            Err(Error::BadSubPacketSize(-1))
        );
        assert_eq!(EmotePacket::decode(&[0, 0, 0, 8, 1, 1, 0x0a]), Err(Error::TruncatedHeader));
    }

    #[test]
    fn unknown_task_is_kept_but_reported_unknown() {
        let p = EmotePacket::decode(&[0, 0, 0, 8, 0x55, 0]).unwrap();
        assert_eq!(p.task(), PacketTask::Unknown);
        assert_eq!(p.task_id, 0x55);
    }

    #[test]
    fn discovery_round_trip() {
        let mut v = Versions::new();
        v.insert(sub::DISCOVERY, 8);
        v.insert(sub::NEW_ANIMATION, 3);
        v.insert(sub::SERVER_TRACK_EMOTE_PLAY, 1);
        let p = config_message(&v);
        let back = EmotePacket::decode(&p.encode().unwrap()).unwrap();
        assert_eq!(back.task(), PacketTask::Config);
        assert_eq!(decode_discovery(back.get(sub::DISCOVERY).unwrap()).unwrap(), v);
    }

    #[test]
    fn player_header_icon_round_trip() {
        let pd = PlayerData { player: Uuid(7), forced: true };
        assert_eq!(decode_player_data(&encode_player_data(pd, 1)).unwrap(), pd);
        let v0 = encode_player_data(pd, 0);
        assert_eq!(v0.body.len(), 16);
        assert!(!decode_player_data(&v0).unwrap().forced);

        let h = Header {
            name: "{\"text\":\"Wave\"}".into(),
            description: String::new(),
            author: "Moi".into(),
            folder: "fun".into(),
            badges: vec!["new".into()],
        };
        assert_eq!(decode_header(&encode_header(&h, 2).unwrap()).unwrap(), h);
        let v1 = decode_header(&encode_header(&h, 1).unwrap()).unwrap();
        assert!(v1.badges.is_empty() && v1.folder.is_empty());

        let icon = encode_icon(&[0x89, b'P', b'N', b'G']).unwrap();
        assert_eq!(decode_icon(&icon).unwrap(), vec![0x89, b'P', b'N', b'G']);
    }

    #[test]
    fn animation_tick_formats() {
        let new = AnimationBlob { format: sub::NEW_ANIMATION, version: 3, tick: 2.5, data: vec![1, 2] };
        let mut p = EmotePacket::new(PacketTask::Stream);
        p.subs.push(encode_animation(&new));
        assert_eq!(decode_animation(&p).unwrap(), Some(new));

        let old = AnimationBlob { format: sub::LEGACY_ANIMATION, version: 4, tick: 7.0, data: vec![9] };
        let mut p = EmotePacket::new(PacketTask::Stream);
        p.subs.push(encode_animation(&old));
        assert_eq!(&p.subs[0].body[..4], &[0, 0, 0, 7]);
        assert_eq!(decode_animation(&p).unwrap(), Some(old));
    }

    #[test]
    fn relay_replaces_player_and_checks_versions() {
        let anim = AnimationBlob { format: sub::NEW_ANIMATION, version: 3, tick: 0.0, data: vec![5; 10] };
        let mut msg = EmotePacket::new(PacketTask::Stream);
        msg.subs.push(encode_animation(&anim));
        msg.subs.push(encode_player_data(PlayerData { player: Uuid(666), forced: false }, 1));

        let mut peer = Versions::new();
        peer.insert(sub::DISCOVERY, 8);
        peer.insert(sub::PLAYER_DATA, 1);
        peer.insert(sub::NEW_ANIMATION, 3);
        let out = relay_to_peer(&msg, Uuid(1), false, &peer).unwrap();
        assert_eq!(decode_player_data(out.get(sub::PLAYER_DATA).unwrap()).unwrap().player, Uuid(1));
        assert_eq!(decode_animation(&out).unwrap().unwrap().data, vec![5; 10]);

        peer.insert(sub::NEW_ANIMATION, 2);
        assert!(relay_to_peer(&msg, Uuid(1), false, &peer).is_none(), "peer too old");
        peer.remove(&sub::NEW_ANIMATION);
        assert!(relay_to_peer(&msg, Uuid(1), false, &peer).is_none(), "peer lacks the format");

        let stop = stop_message(Uuid(3), None);
        let out = relay_to_peer(&stop, Uuid(1), false, &{
            let mut v = Versions::new();
            v.insert(sub::STOP, 1);
            v
        })
        .unwrap();
        assert_eq!(decode_stop(out.get(sub::STOP).unwrap()).unwrap(), Uuid(3));
        assert!(relay_to_peer(&config_message(&Versions::new()), Uuid(1), false, &Versions::new()).is_none());
    }
}
