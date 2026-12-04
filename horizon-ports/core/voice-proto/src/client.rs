//! Client side of the UDP handshake and keep-alive.
//!
//! Sequence (checked against the server's code, see `research/PROTOCOLES.md`):
//! 1. send `Authenticate` until the server answers;
//! 2. on `AuthenticateAck`, send its nonce back in `ConnectionCheck` (from the same socket);
//! 3. on `ConnectionCheckAck`, the connection is up;
//! 4. answer every `KeepAlive` with a `KeepAlive` and every `Ping` with the same `Ping`.
//!
//! The resend interval and the handshake timeout are this implementation's choices: the
//! server accepts repeated `Authenticate` and `ConnectionCheck` packets.
//!
//! All times are milliseconds on a monotonic clock supplied by the caller.

use crate::udp::{UdpPacket, NONCE_SIZE};

/// Resend interval for handshake packets, in milliseconds.
pub const DEFAULT_RESEND_MS: u64 = 1000;
/// Give up the handshake after this long without an answer, in milliseconds.
pub const DEFAULT_HANDSHAKE_TIMEOUT_MS: u64 = 10_000;
/// The server drops a connection after this many keep-alive intervals without an answer;
/// the client uses the same rule for the server.
pub const KEEP_ALIVE_TIMEOUT_FACTOR: u64 = 10;

/// Connection state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Sending `Authenticate`.
    Authenticating,
    /// Sending `ConnectionCheck` with the server's nonce.
    Validating {
        /// Nonce to send back.
        nonce: [u8; NONCE_SIZE],
    },
    /// Validated: audio can flow.
    Connected,
    /// The server stopped answering. Ask for a new secret to start again.
    TimedOut,
}

/// What [`ClientConnection::handle`] wants the caller to do.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Handled {
    /// Packet to send back right away.
    pub reply: Option<UdpPacket>,
    /// The connection just became [`State::Connected`].
    pub connected: bool,
    /// The packet is a sound packet for the audio pipeline.
    pub sound: bool,
}

/// Client handshake and keep-alive state machine.
#[derive(Debug, Clone)]
pub struct ClientConnection {
    state: State,
    keep_alive_ms: u64,
    resend_ms: u64,
    handshake_timeout_ms: u64,
    started: u64,
    last_handshake_sent: Option<u64>,
    last_received: u64,
}

impl ClientConnection {
    /// Starts a handshake at `now`, with the keep-alive interval from `voicechat:secret`.
    pub fn new(now: u64, keep_alive_ms: i32) -> Self {
        ClientConnection {
            state: State::Authenticating,
            keep_alive_ms: u64::try_from(keep_alive_ms.max(1)).unwrap_or(1000),
            resend_ms: DEFAULT_RESEND_MS,
            handshake_timeout_ms: DEFAULT_HANDSHAKE_TIMEOUT_MS,
            started: now,
            last_handshake_sent: None,
            last_received: now,
        }
    }

    /// Changes the handshake resend interval.
    pub fn with_resend_interval(mut self, ms: u64) -> Self {
        self.resend_ms = ms.max(1);
        self
    }

    /// Changes the handshake timeout.
    pub fn with_handshake_timeout(mut self, ms: u64) -> Self {
        self.handshake_timeout_ms = ms;
        self
    }

    /// Current state.
    pub fn state(&self) -> State {
        self.state
    }

    /// True once validated.
    pub fn is_connected(&self) -> bool {
        self.state == State::Connected
    }

    /// Call regularly (every tick). Returns a handshake packet to send, if one is due,
    /// and moves to [`State::TimedOut`] when the server stopped answering.
    pub fn poll(&mut self, now: u64) -> Option<UdpPacket> {
        match self.state {
            State::TimedOut => None,
            State::Connected => {
                if now.saturating_sub(self.last_received) >= self.keep_alive_ms * KEEP_ALIVE_TIMEOUT_FACTOR {
                    self.state = State::TimedOut;
                }
                None
            }
            State::Authenticating | State::Validating { .. } => {
                if now.saturating_sub(self.started) >= self.handshake_timeout_ms
                    && now.saturating_sub(self.last_received) >= self.handshake_timeout_ms
                {
                    self.state = State::TimedOut;
                    return None;
                }
                let due = self.last_handshake_sent.is_none_or(|t| now.saturating_sub(t) >= self.resend_ms);
                if !due {
                    return None;
                }
                self.last_handshake_sent = Some(now);
                Some(match self.state {
                    State::Validating { nonce } => UdpPacket::ConnectionCheck { nonce },
                    _ => UdpPacket::Authenticate,
                })
            }
        }
    }

    /// Handles a packet received from the server.
    pub fn handle(&mut self, now: u64, packet: &UdpPacket) -> Handled {
        if self.state == State::TimedOut {
            return Handled::default();
        }
        self.last_received = now;
        match packet {
            UdpPacket::AuthenticateAck { nonce } => {
                if matches!(self.state, State::Authenticating | State::Validating { .. }) {
                    self.state = State::Validating { nonce: *nonce };
                    self.last_handshake_sent = Some(now);
                    return Handled { reply: Some(UdpPacket::ConnectionCheck { nonce: *nonce }), ..Default::default() };
                }
                Handled::default()
            }
            UdpPacket::ConnectionCheckAck => {
                let was_connected = self.is_connected();
                if matches!(self.state, State::Validating { .. }) {
                    self.state = State::Connected;
                }
                Handled { connected: !was_connected && self.is_connected(), ..Default::default() }
            }
            UdpPacket::KeepAlive => Handled { reply: Some(UdpPacket::KeepAlive), ..Default::default() },
            UdpPacket::Ping { .. } => Handled { reply: Some(packet.clone()), ..Default::default() },
            p if p.is_sound() => Handled { sound: self.is_connected(), ..Default::default() },
            _ => Handled::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hp_netbuf::Uuid;

    #[test]
    fn full_handshake() {
        let mut c = ClientConnection::new(0, 1000);
        assert_eq!(c.poll(0), Some(UdpPacket::Authenticate));
        assert_eq!(c.poll(500), None, "not due yet");
        assert_eq!(c.poll(1000), Some(UdpPacket::Authenticate), "resent");

        let h = c.handle(1100, &UdpPacket::AuthenticateAck { nonce: [5; 16] });
        assert_eq!(h.reply, Some(UdpPacket::ConnectionCheck { nonce: [5; 16] }));
        assert_eq!(c.state(), State::Validating { nonce: [5; 16] });
        assert_eq!(c.poll(1500), None);
        assert_eq!(c.poll(2100), Some(UdpPacket::ConnectionCheck { nonce: [5; 16] }), "resent");

        let h = c.handle(2200, &UdpPacket::ConnectionCheckAck);
        assert!(h.connected);
        assert!(c.is_connected());
        assert!(!c.handle(2300, &UdpPacket::ConnectionCheckAck).connected, "only reported once");
        assert_eq!(c.poll(2400), None, "nothing to send once connected");
    }

    #[test]
    fn keep_alive_and_ping_are_answered() {
        let mut c = ClientConnection::new(0, 1000);
        c.handle(0, &UdpPacket::AuthenticateAck { nonce: [0; 16] });
        c.handle(0, &UdpPacket::ConnectionCheckAck);
        assert_eq!(c.handle(10, &UdpPacket::KeepAlive).reply, Some(UdpPacket::KeepAlive));
        let ping = UdpPacket::Ping { id: Uuid(1), timestamp: 99 };
        assert_eq!(c.handle(20, &ping).reply, Some(ping));
        let sound = UdpPacket::GroupSound { channel: Uuid(1), sender: Uuid(1), data: vec![], sequence: 0, category: None };
        assert!(c.handle(30, &sound).sound);
    }

    #[test]
    fn times_out_after_ten_keep_alives() {
        let mut c = ClientConnection::new(0, 1000);
        c.handle(0, &UdpPacket::AuthenticateAck { nonce: [0; 16] });
        c.handle(0, &UdpPacket::ConnectionCheckAck);
        c.poll(9_999);
        assert!(c.is_connected());
        c.poll(10_000);
        assert_eq!(c.state(), State::TimedOut);
        assert_eq!(c.handle(10_001, &UdpPacket::KeepAlive), Handled::default());
    }

    #[test]
    fn handshake_gives_up_without_answer() {
        let mut c = ClientConnection::new(0, 1000).with_handshake_timeout(3000);
        for t in (0..3000).step_by(1000) {
            assert_eq!(c.poll(t), Some(UdpPacket::Authenticate));
        }
        assert_eq!(c.poll(3000), None);
        assert_eq!(c.state(), State::TimedOut);
    }

    #[test]
    fn sound_ignored_before_connection() {
        let mut c = ClientConnection::new(0, 1000);
        let sound = UdpPacket::GroupSound { channel: Uuid(1), sender: Uuid(1), data: vec![], sequence: 0, category: None };
        assert!(!c.handle(1, &sound).sound);
    }
}
