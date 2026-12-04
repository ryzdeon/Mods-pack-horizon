//! Voice packets and their UDP envelope.
//!
//! Datagram layout:
//! * client to server: `0xFF`, connection id (UUID), VarInt length, encrypted payload;
//! * server to client: `0xFF`, VarInt length, encrypted payload.
//!
//! The encrypted payload holds one type byte followed by the packet body
//! (see [`crate::crypto`] for the encryption).

use hp_netbuf::{Reader, Uuid, Writer};

use crate::crypto::VoiceSecret;
use crate::{enc, Error, Result, MAX_OPUS_PAYLOAD_SIZE};

/// First byte of every datagram.
pub const MAGIC: u8 = 0xFF;
/// Largest encrypted payload accepted in a datagram, in bytes.
pub const MAX_PACKET_SIZE: usize = 2048;
/// Size of the handshake nonces, in bytes.
pub const NONCE_SIZE: usize = 16;
/// Longest category id in a sound packet.
pub const MAX_CATEGORY_LENGTH: usize = 16;

const WHISPER_FLAG: u8 = 0b01;
const CATEGORY_FLAG: u8 = 0b10;

/// One voice packet.
#[derive(Debug, Clone, PartialEq)]
pub enum UdpPacket {
    /// 0x01, client to server: one Opus frame from the microphone.
    Mic {
        /// Opus frame (at most 1275 bytes).
        data: Vec<u8>,
        /// Increasing sequence number.
        sequence: i64,
        /// The player is whispering.
        whispering: bool,
    },
    /// 0x02, server to client: a player's voice, positioned on that player.
    PlayerSound {
        /// Audio channel id (the speaking player's UUID for proximity voice).
        channel: Uuid,
        /// Speaking player.
        sender: Uuid,
        /// Opus frame.
        data: Vec<u8>,
        /// Sequence number; negative for audio produced on the server.
        sequence: i64,
        /// Audible distance.
        distance: f32,
        /// Whispering.
        whispering: bool,
        /// Volume category.
        category: Option<String>,
    },
    /// 0x03, server to client: a group member's voice, not positioned.
    GroupSound {
        /// Audio channel id.
        channel: Uuid,
        /// Speaking player.
        sender: Uuid,
        /// Opus frame.
        data: Vec<u8>,
        /// Sequence number.
        sequence: i64,
        /// Volume category.
        category: Option<String>,
    },
    /// 0x04, server to client: audio coming from a fixed position.
    LocationSound {
        /// Audio channel id.
        channel: Uuid,
        /// Source.
        sender: Uuid,
        /// Position (x, y, z).
        position: [f64; 3],
        /// Opus frame.
        data: Vec<u8>,
        /// Sequence number.
        sequence: i64,
        /// Audible distance.
        distance: f32,
        /// Volume category.
        category: Option<String>,
    },
    /// 0x05, client to server: start of the handshake.
    Authenticate,
    /// 0x06, server to client: nonce to send back.
    AuthenticateAck {
        /// Nonce chosen by the server.
        nonce: [u8; NONCE_SIZE],
    },
    /// 0x07, both ways: latency measurement; the receiver sends it back unchanged.
    Ping {
        /// Ping id.
        id: Uuid,
        /// Sender's timestamp.
        timestamp: i64,
    },
    /// 0x08, both ways: keep-alive; the client answers each one.
    KeepAlive,
    /// 0x09, client to server: sends the nonce back from the same address.
    ConnectionCheck {
        /// Nonce received in [`UdpPacket::AuthenticateAck`].
        nonce: [u8; NONCE_SIZE],
    },
    /// 0x0A, server to client: the connection is validated.
    ConnectionCheckAck,
}

impl UdpPacket {
    /// Type byte.
    pub fn type_id(&self) -> u8 {
        match self {
            UdpPacket::Mic { .. } => 0x01,
            UdpPacket::PlayerSound { .. } => 0x02,
            UdpPacket::GroupSound { .. } => 0x03,
            UdpPacket::LocationSound { .. } => 0x04,
            UdpPacket::Authenticate => 0x05,
            UdpPacket::AuthenticateAck { .. } => 0x06,
            UdpPacket::Ping { .. } => 0x07,
            UdpPacket::KeepAlive => 0x08,
            UdpPacket::ConnectionCheck { .. } => 0x09,
            UdpPacket::ConnectionCheckAck => 0x0A,
        }
    }

    /// How long the packet stays useful after it was received, if limited.
    /// Only microphone packets have a known limit (500 ms).
    pub fn ttl_ms(&self) -> Option<u64> {
        match self {
            UdpPacket::Mic { .. } => Some(500),
            _ => None,
        }
    }

    /// True for the three sound packets the server sends.
    pub fn is_sound(&self) -> bool {
        matches!(self, UdpPacket::PlayerSound { .. } | UdpPacket::GroupSound { .. } | UdpPacket::LocationSound { .. })
    }

    /// Unencrypted payload: type byte, then body.
    pub fn encode_plain(&self) -> Result<Vec<u8>> {
        let mut w = Writer::with_capacity(64);
        w.u8(self.type_id());
        match self {
            UdpPacket::Mic { data, sequence, whispering } => {
                audio(&mut w, data)?;
                w.i64(*sequence).bool(*whispering);
            }
            UdpPacket::PlayerSound { channel, sender, data, sequence, distance, whispering, category } => {
                w.uuid(*channel).uuid(*sender);
                audio(&mut w, data)?;
                w.i64(*sequence).f32(*distance);
                flags_and_category(&mut w, *whispering, category)?;
            }
            UdpPacket::GroupSound { channel, sender, data, sequence, category } => {
                w.uuid(*channel).uuid(*sender);
                audio(&mut w, data)?;
                w.i64(*sequence);
                flags_and_category(&mut w, false, category)?;
            }
            UdpPacket::LocationSound { channel, sender, position, data, sequence, distance, category } => {
                w.uuid(*channel).uuid(*sender).f64(position[0]).f64(position[1]).f64(position[2]);
                audio(&mut w, data)?;
                w.i64(*sequence).f32(*distance);
                flags_and_category(&mut w, false, category)?;
            }
            UdpPacket::Authenticate | UdpPacket::KeepAlive | UdpPacket::ConnectionCheckAck => {}
            UdpPacket::AuthenticateAck { nonce } | UdpPacket::ConnectionCheck { nonce } => {
                w.bytes(nonce);
            }
            UdpPacket::Ping { id, timestamp } => {
                w.uuid(*id).i64(*timestamp);
            }
        }
        Ok(w.into_vec())
    }

    /// Decodes an unencrypted payload.
    pub fn decode_plain(plain: &[u8]) -> Result<Self> {
        let mut r = Reader::new(plain);
        let kind = r.u8()?;
        let p = match kind {
            0x01 => UdpPacket::Mic {
                data: r.byte_array(MAX_OPUS_PAYLOAD_SIZE)?.to_vec(),
                sequence: r.i64()?,
                whispering: r.bool()?,
            },
            0x02 => {
                let channel = r.uuid()?;
                let sender = r.uuid()?;
                let data = r.byte_array(MAX_OPUS_PAYLOAD_SIZE)?.to_vec();
                let sequence = r.i64()?;
                let distance = r.f32()?;
                let (whispering, category) = read_flags(&mut r)?;
                UdpPacket::PlayerSound { channel, sender, data, sequence, distance, whispering, category }
            }
            0x03 => {
                let channel = r.uuid()?;
                let sender = r.uuid()?;
                let data = r.byte_array(MAX_OPUS_PAYLOAD_SIZE)?.to_vec();
                let sequence = r.i64()?;
                let (_, category) = read_flags(&mut r)?;
                UdpPacket::GroupSound { channel, sender, data, sequence, category }
            }
            0x04 => {
                let channel = r.uuid()?;
                let sender = r.uuid()?;
                let position = [r.f64()?, r.f64()?, r.f64()?];
                let data = r.byte_array(MAX_OPUS_PAYLOAD_SIZE)?.to_vec();
                let sequence = r.i64()?;
                let distance = r.f32()?;
                let (_, category) = read_flags(&mut r)?;
                UdpPacket::LocationSound { channel, sender, position, data, sequence, distance, category }
            }
            0x05 => UdpPacket::Authenticate,
            0x06 => UdpPacket::AuthenticateAck { nonce: nonce(&mut r)? },
            0x07 => UdpPacket::Ping { id: r.uuid()?, timestamp: r.i64()? },
            0x08 => UdpPacket::KeepAlive,
            0x09 => UdpPacket::ConnectionCheck { nonce: nonce(&mut r)? },
            0x0A => UdpPacket::ConnectionCheckAck,
            other => return Err(Error::UnknownPacketType(other)),
        };
        Ok(p)
    }
}

fn audio(w: &mut Writer, data: &[u8]) -> Result<()> {
    enc(w.byte_array(data, MAX_OPUS_PAYLOAD_SIZE), "audio frame larger than 1275 bytes").map(|_| ())
}

fn flags_and_category(w: &mut Writer, whispering: bool, category: &Option<String>) -> Result<()> {
    let mut flags = 0u8;
    if whispering {
        flags |= WHISPER_FLAG;
    }
    if category.is_some() {
        flags |= CATEGORY_FLAG;
    }
    w.u8(flags);
    if let Some(c) = category {
        enc(w.mc_string(c, MAX_CATEGORY_LENGTH), "category longer than 16 characters")?;
    }
    Ok(())
}

fn read_flags(r: &mut Reader<'_>) -> Result<(bool, Option<String>)> {
    let flags = r.u8()?;
    let category = if flags & CATEGORY_FLAG != 0 { Some(r.mc_string(MAX_CATEGORY_LENGTH)?) } else { None };
    Ok((flags & WHISPER_FLAG != 0, category))
}

fn nonce(r: &mut Reader<'_>) -> Result<[u8; NONCE_SIZE]> {
    let mut n = [0u8; NONCE_SIZE];
    n.copy_from_slice(r.take(NONCE_SIZE)?);
    Ok(n)
}

/// Builds a client-to-server datagram.
pub fn seal_to_server(secret: &VoiceSecret, connection_id: Uuid, packet: &UdpPacket) -> Result<Vec<u8>> {
    let payload = secret.encrypt(&packet.encode_plain()?)?;
    let mut w = Writer::with_capacity(1 + 16 + 3 + payload.len());
    w.u8(MAGIC).uuid(connection_id);
    enc(w.byte_array(&payload, MAX_PACKET_SIZE), "voice packet larger than 2048 bytes")?;
    Ok(w.into_vec())
}

/// Builds a server-to-client datagram.
pub fn seal_to_client(secret: &VoiceSecret, packet: &UdpPacket) -> Result<Vec<u8>> {
    let payload = secret.encrypt(&packet.encode_plain()?)?;
    let mut w = Writer::with_capacity(1 + 3 + payload.len());
    w.u8(MAGIC);
    enc(w.byte_array(&payload, MAX_PACKET_SIZE), "voice packet larger than 2048 bytes")?;
    Ok(w.into_vec())
}

/// Splits a client-to-server datagram into its connection id and encrypted payload.
/// The server then looks up the secret of that connection and calls [`open_payload`].
pub fn split_server_bound(datagram: &[u8]) -> Result<(Uuid, &[u8])> {
    let mut r = Reader::new(datagram);
    let magic = r.u8()?;
    if magic != MAGIC {
        return Err(Error::BadMagic(magic));
    }
    let id = r.uuid()?;
    Ok((id, r.byte_array(MAX_PACKET_SIZE)?))
}

/// Extracts the encrypted payload of a server-to-client datagram.
pub fn split_client_bound(datagram: &[u8]) -> Result<&[u8]> {
    let mut r = Reader::new(datagram);
    let magic = r.u8()?;
    if magic != MAGIC {
        return Err(Error::BadMagic(magic));
    }
    Ok(r.byte_array(MAX_PACKET_SIZE)?)
}

/// Decrypts and decodes an encrypted payload.
pub fn open_payload(secret: &VoiceSecret, payload: &[u8]) -> Result<UdpPacket> {
    UdpPacket::decode_plain(&secret.decrypt(payload)?)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn all_packets() -> Vec<UdpPacket> {
        vec![
            UdpPacket::Mic { data: vec![1, 2, 3], sequence: 42, whispering: true },
            UdpPacket::PlayerSound {
                channel: Uuid(1),
                sender: Uuid(1),
                data: vec![9; 100],
                sequence: 7,
                distance: 48.0,
                whispering: false,
                category: Some("music".into()),
            },
            UdpPacket::GroupSound { channel: Uuid(2), sender: Uuid(3), data: vec![], sequence: -1, category: None },
            UdpPacket::LocationSound {
                channel: Uuid(4),
                sender: Uuid(5),
                position: [1.5, 64.0, -3.25],
                data: vec![0xaa; 1275],
                sequence: 1,
                distance: 16.0,
                category: None,
            },
            UdpPacket::Authenticate,
            UdpPacket::AuthenticateAck { nonce: [3; 16] },
            UdpPacket::Ping { id: Uuid(77), timestamp: 123456 },
            UdpPacket::KeepAlive,
            UdpPacket::ConnectionCheck { nonce: [4; 16] },
            UdpPacket::ConnectionCheckAck,
        ]
    }

    #[test]
    fn plain_round_trip_for_every_type() {
        for (i, p) in all_packets().into_iter().enumerate() {
            let bytes = p.encode_plain().unwrap();
            assert_eq!(bytes[0] as usize, i + 1, "type byte of {p:?}");
            assert_eq!(UdpPacket::decode_plain(&bytes).unwrap(), p);
        }
    }

    #[test]
    fn mic_layout() {
        let p = UdpPacket::Mic { data: vec![0xab, 0xcd], sequence: 1, whispering: true };
        assert_eq!(p.encode_plain().unwrap(), vec![0x01, 0x02, 0xab, 0xcd, 0, 0, 0, 0, 0, 0, 0, 1, 1]);
        assert_eq!(p.ttl_ms(), Some(500));
    }

    #[test]
    fn whisper_and_category_flags() {
        let p = UdpPacket::PlayerSound {
            channel: Uuid(0),
            sender: Uuid(0),
            data: vec![],
            sequence: 0,
            distance: 24.0,
            whispering: true,
            category: Some("ab".into()),
        };
        let bytes = p.encode_plain().unwrap();
        // type + 2 uuids + empty array + seq + distance = 1 + 32 + 1 + 8 + 4 = 46
        assert_eq!(bytes[46], 0b11);
        assert_eq!(&bytes[47..], &[2, b'a', b'b']);
    }

    #[test]
    fn oversized_audio_is_refused() {
        let p = UdpPacket::Mic { data: vec![0; 1276], sequence: 0, whispering: false };
        assert!(p.encode_plain().is_err());
    }

    #[test]
    fn datagram_round_trip_both_directions() {
        let secret = VoiceSecret::generate();
        let conn = Uuid(0xdead_beef);
        for p in all_packets() {
            let d = seal_to_server(&secret, conn, &p).unwrap();
            assert_eq!(d[0], MAGIC);
            let (id, payload) = split_server_bound(&d).unwrap();
            assert_eq!(id, conn);
            assert_eq!(open_payload(&secret, payload).unwrap(), p);

            let d = seal_to_client(&secret, &p).unwrap();
            let payload = split_client_bound(&d).unwrap();
            assert_eq!(open_payload(&secret, payload).unwrap(), p);
        }
    }

    #[test]
    fn bad_datagrams() {
        assert_eq!(split_client_bound(&[0x00, 0x00]), Err(Error::BadMagic(0)));
        assert!(split_server_bound(&[MAGIC, 1, 2]).is_err());
        assert_eq!(UdpPacket::decode_plain(&[0x42]), Err(Error::UnknownPacketType(0x42)));
        let secret = VoiceSecret::generate();
        let d = seal_to_client(&secret, &UdpPacket::KeepAlive).unwrap();
        let wrong = VoiceSecret::generate();
        assert_eq!(open_payload(&wrong, split_client_bound(&d).unwrap()), Err(Error::Crypto));
    }
}
