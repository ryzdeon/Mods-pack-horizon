//! Server side: secrets, handshake nonces and validated connections.
//!
//! A Java client with Simple Voice Chat can use a Horizon server running this code.
//! Rules followed (from the reference server's behaviour):
//! * the nonce in `AuthenticateAck` is a MAC of the connection id and the sender's address,
//!   so `ConnectionCheck` is accepted only from the address that received the nonce;
//! * a repeated `ConnectionCheck` from the same address gets a new `ConnectionCheckAck`;
//! * a `ConnectionCheck` for an already validated connection from another address is ignored;
//! * connections that do not answer keep-alives for 10 intervals are dropped.
//!
//! The nonce only has to be checked by the server that issued it, so its exact MAC
//! (here HMAC-SHA-256 truncated to 16 bytes) does not need to match the Java server.

use std::collections::HashMap;
use std::net::SocketAddr;

use aes_gcm::aead::rand_core::RngCore;
use aes_gcm::aead::OsRng;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use hp_netbuf::Uuid;

use crate::client::KEEP_ALIVE_TIMEOUT_FACTOR;
use crate::crypto::VoiceSecret;
use crate::udp::{self, UdpPacket, NONCE_SIZE};
use crate::Result;

type HmacSha256 = Hmac<Sha256>;

/// Issues and checks handshake nonces.
#[derive(Clone)]
pub struct NonceIssuer {
    key: [u8; 32],
}

impl std::fmt::Debug for NonceIssuer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NonceIssuer(..)")
    }
}

impl NonceIssuer {
    /// A new issuer with a random key (one per server start).
    pub fn generate() -> Self {
        let mut key = [0u8; 32];
        OsRng.fill_bytes(&mut key);
        NonceIssuer { key }
    }

    /// An issuer with a fixed key (tests).
    pub fn from_key(key: [u8; 32]) -> Self {
        NonceIssuer { key }
    }

    fn mac(&self, connection_id: Uuid, address: &SocketAddr) -> HmacSha256 {
        // HMAC accepts keys of any length: this cannot fail.
        let mut mac = match HmacSha256::new_from_slice(&self.key) {
            Ok(m) => m,
            Err(_) => unreachable!("HMAC accepts any key length"),
        };
        mac.update(&connection_id.to_bytes());
        match address {
            SocketAddr::V4(a) => mac.update(&a.ip().octets()),
            SocketAddr::V6(a) => mac.update(&a.ip().octets()),
        }
        mac.update(&address.port().to_be_bytes());
        mac
    }

    /// The nonce for this connection and address.
    pub fn issue(&self, connection_id: Uuid, address: &SocketAddr) -> [u8; NONCE_SIZE] {
        let full = self.mac(connection_id, address).finalize().into_bytes();
        let mut out = [0u8; NONCE_SIZE];
        out.copy_from_slice(&full[..NONCE_SIZE]);
        out
    }

    /// Constant-time check of a nonce sent back by a client.
    pub fn verify(&self, connection_id: Uuid, address: &SocketAddr, nonce: &[u8; NONCE_SIZE]) -> bool {
        self.mac(connection_id, address).verify_truncated_left(nonce).is_ok()
    }
}

#[derive(Debug, Clone)]
struct Session {
    player: Uuid,
    secret: VoiceSecret,
    address: Option<SocketAddr>,
    authenticated: bool,
    last_keep_alive_response: u64,
}

/// What [`ServerSessions::handle`] produced.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ServerAction {
    /// Packet to send back to the sender's address.
    pub reply: Option<UdpPacket>,
    /// This player's connection was just validated.
    pub connected: Option<Uuid>,
    /// A microphone frame from this player, to route to listeners.
    pub mic: Option<(Uuid, UdpPacket)>,
}

/// What [`ServerSessions::tick`] produced.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TickResult {
    /// Players to send a `KeepAlive` to.
    pub keep_alive: Vec<Uuid>,
    /// Players whose connection was dropped.
    pub timed_out: Vec<Uuid>,
}

/// All voice connections of a server.
#[derive(Debug)]
pub struct ServerSessions {
    issuer: NonceIssuer,
    keep_alive_ms: u64,
    sessions: HashMap<Uuid, Session>,
    by_player: HashMap<Uuid, Uuid>,
    last_keep_alive: u64,
}

impl ServerSessions {
    /// A new registry.
    pub fn new(issuer: NonceIssuer, keep_alive_ms: u64) -> Self {
        ServerSessions {
            issuer,
            keep_alive_ms: keep_alive_ms.max(1),
            sessions: HashMap::new(),
            by_player: HashMap::new(),
            last_keep_alive: 0,
        }
    }

    /// Creates (or replaces) the secret of a player who sent a compatible
    /// `voicechat:request_secret`. Returns the secret and the connection id to put in
    /// `voicechat:secret`.
    pub fn create_secret(&mut self, player: Uuid) -> (VoiceSecret, Uuid) {
        self.remove_player(player);
        let secret = VoiceSecret::generate();
        let mut id = [0u8; 16];
        OsRng.fill_bytes(&mut id);
        let connection_id = Uuid(u128::from_be_bytes(id));
        self.sessions.insert(
            connection_id,
            Session { player, secret: secret.clone(), address: None, authenticated: false, last_keep_alive_response: 0 },
        );
        self.by_player.insert(player, connection_id);
        (secret, connection_id)
    }

    /// Forgets a player (disconnect).
    pub fn remove_player(&mut self, player: Uuid) {
        if let Some(id) = self.by_player.remove(&player) {
            self.sessions.remove(&id);
        }
    }

    /// Secret of a connection id, to decrypt a datagram (see [`udp::split_server_bound`]).
    pub fn secret(&self, connection_id: Uuid) -> Option<&VoiceSecret> {
        self.sessions.get(&connection_id).map(|s| &s.secret)
    }

    /// Validated address of a player.
    pub fn address(&self, player: Uuid) -> Option<SocketAddr> {
        let id = self.by_player.get(&player)?;
        self.sessions.get(id)?.address
    }

    /// True if the player's voice connection is validated.
    pub fn is_connected(&self, player: Uuid) -> bool {
        self.address(player).is_some()
    }

    /// Encrypts a packet for a validated player. Returns the address and the datagram.
    pub fn seal_for(&self, player: Uuid, packet: &UdpPacket) -> Option<Result<(SocketAddr, Vec<u8>)>> {
        let id = self.by_player.get(&player)?;
        let s = self.sessions.get(id)?;
        let addr = s.address?;
        Some(udp::seal_to_client(&s.secret, packet).map(|d| (addr, d)))
    }

    /// Encrypts a reply to an address that is not validated yet (handshake replies).
    pub fn seal_reply(&self, connection_id: Uuid, packet: &UdpPacket) -> Option<Result<Vec<u8>>> {
        let s = self.sessions.get(&connection_id)?;
        Some(udp::seal_to_client(&s.secret, packet))
    }

    /// Handles a decrypted packet received from `from` on connection `connection_id`.
    pub fn handle(&mut self, now: u64, connection_id: Uuid, from: SocketAddr, packet: UdpPacket) -> ServerAction {
        let Some(session) = self.sessions.get_mut(&connection_id) else {
            return ServerAction::default();
        };
        match packet {
            UdpPacket::Authenticate => {
                session.authenticated = true;
                let nonce = self.issuer.issue(connection_id, &from);
                ServerAction { reply: Some(UdpPacket::AuthenticateAck { nonce }), ..Default::default() }
            }
            UdpPacket::ConnectionCheck { nonce } => {
                if !self.issuer.verify(connection_id, &from, &nonce) {
                    return ServerAction::default();
                }
                match session.address {
                    Some(addr) if addr == from => {
                        ServerAction { reply: Some(UdpPacket::ConnectionCheckAck), ..Default::default() }
                    }
                    Some(_) => ServerAction::default(),
                    None => {
                        session.address = Some(from);
                        session.last_keep_alive_response = now;
                        ServerAction {
                            reply: Some(UdpPacket::ConnectionCheckAck),
                            connected: Some(session.player),
                            ..Default::default()
                        }
                    }
                }
            }
            other => {
                // Everything else needs a validated connection from the same address.
                if session.address != Some(from) {
                    return ServerAction::default();
                }
                match other {
                    UdpPacket::KeepAlive => {
                        session.last_keep_alive_response = now;
                        ServerAction::default()
                    }
                    mic @ UdpPacket::Mic { .. } => ServerAction { mic: Some((session.player, mic)), ..Default::default() },
                    _ => ServerAction::default(),
                }
            }
        }
    }

    /// Call regularly: says who needs a keep-alive and drops silent connections.
    pub fn tick(&mut self, now: u64) -> TickResult {
        let mut result = TickResult::default();
        if now.saturating_sub(self.last_keep_alive) < self.keep_alive_ms {
            return result;
        }
        self.last_keep_alive = now;
        let limit = self.keep_alive_ms * KEEP_ALIVE_TIMEOUT_FACTOR;
        let dead: Vec<Uuid> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.address.is_some() && now.saturating_sub(s.last_keep_alive_response) >= limit)
            .map(|(id, _)| *id)
            .collect();
        for id in dead {
            if let Some(s) = self.sessions.remove(&id) {
                self.by_player.remove(&s.player);
                result.timed_out.push(s.player);
            }
        }
        result.keep_alive = self.sessions.values().filter(|s| s.address.is_some()).map(|s| s.player).collect();
        result.keep_alive.sort();
        result
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::client::ClientConnection;

    fn addr(port: u16) -> SocketAddr {
        SocketAddr::from(([192, 168, 1, 10], port))
    }

    #[test]
    fn nonce_is_bound_to_address() {
        let issuer = NonceIssuer::from_key([1; 32]);
        let n = issuer.issue(Uuid(5), &addr(1000));
        assert!(issuer.verify(Uuid(5), &addr(1000), &n));
        assert!(!issuer.verify(Uuid(5), &addr(1001), &n));
        assert!(!issuer.verify(Uuid(6), &addr(1000), &n));
    }

    #[test]
    fn client_and_server_complete_the_handshake_over_encrypted_datagrams() {
        let player = Uuid(42);
        let mut server = ServerSessions::new(NonceIssuer::generate(), 1000);
        let (secret, conn) = server.create_secret(player);
        let mut client = ClientConnection::new(0, 1000);
        let from = addr(50000);

        // Client -> server: Authenticate.
        let out = client.poll(0).unwrap();
        let datagram = udp::seal_to_server(&secret, conn, &out).unwrap();
        let (id, payload) = udp::split_server_bound(&datagram).unwrap();
        let packet = udp::open_payload(server.secret(id).unwrap(), payload).unwrap();
        let action = server.handle(0, id, from, packet);

        // Server -> client: AuthenticateAck.
        let reply = server.seal_reply(id, action.reply.as_ref().unwrap()).unwrap().unwrap();
        let ack = udp::open_payload(&secret, udp::split_client_bound(&reply).unwrap()).unwrap();
        let check = client.handle(1, &ack).reply.unwrap();

        // Client -> server: ConnectionCheck.
        let datagram = udp::seal_to_server(&secret, conn, &check).unwrap();
        let (id, payload) = udp::split_server_bound(&datagram).unwrap();
        let packet = udp::open_payload(server.secret(id).unwrap(), payload).unwrap();
        let action = server.handle(2, id, from, packet);
        assert_eq!(action.connected, Some(player));
        assert!(server.is_connected(player));

        // Server -> client: ConnectionCheckAck.
        let (to, datagram) = server.seal_for(player, action.reply.as_ref().unwrap()).unwrap().unwrap();
        assert_eq!(to, from);
        let ack = udp::open_payload(&secret, udp::split_client_bound(&datagram).unwrap()).unwrap();
        assert!(client.handle(3, &ack).connected);
    }

    #[test]
    fn check_from_another_address_is_ignored() {
        let mut server = ServerSessions::new(NonceIssuer::generate(), 1000);
        let (_, conn) = server.create_secret(Uuid(1));
        let nonce = match server.handle(0, conn, addr(1), UdpPacket::Authenticate).reply {
            Some(UdpPacket::AuthenticateAck { nonce }) => nonce,
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(server.handle(1, conn, addr(2), UdpPacket::ConnectionCheck { nonce }), ServerAction::default());
        assert!(server.handle(1, conn, addr(1), UdpPacket::ConnectionCheck { nonce }).connected.is_some());
        // Repeated check from the same address: acknowledged again, not reported again.
        let again = server.handle(2, conn, addr(1), UdpPacket::ConnectionCheck { nonce });
        assert_eq!(again.reply, Some(UdpPacket::ConnectionCheckAck));
        assert_eq!(again.connected, None);
    }

    #[test]
    fn mic_needs_validated_address_and_keep_alive_timeout() {
        let player = Uuid(9);
        let mut server = ServerSessions::new(NonceIssuer::generate(), 1000);
        let (_, conn) = server.create_secret(player);
        let mic = UdpPacket::Mic { data: vec![1], sequence: 0, whispering: false };
        assert_eq!(server.handle(0, conn, addr(1), mic.clone()).mic, None);

        server.handle(0, conn, addr(1), UdpPacket::Authenticate);
        let nonce = server.issuer.issue(conn, &addr(1));
        server.handle(0, conn, addr(1), UdpPacket::ConnectionCheck { nonce });
        assert_eq!(server.handle(5, conn, addr(1), mic.clone()).mic, Some((player, mic)));

        assert_eq!(server.tick(1000).keep_alive, vec![player]);
        server.handle(1500, conn, addr(1), UdpPacket::KeepAlive);
        assert!(server.tick(11_000).timed_out.is_empty());
        let t = server.tick(11_500 + 10_000);
        assert_eq!(t.timed_out, vec![player]);
        assert!(!server.is_connected(player));
    }

    #[test]
    fn new_secret_replaces_old_connection() {
        let mut server = ServerSessions::new(NonceIssuer::generate(), 1000);
        let (_, first) = server.create_secret(Uuid(1));
        let (_, second) = server.create_secret(Uuid(1));
        assert!(server.secret(first).is_none());
        assert!(server.secret(second).is_some());
    }
}
