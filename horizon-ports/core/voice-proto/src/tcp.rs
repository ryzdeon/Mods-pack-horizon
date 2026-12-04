//! Payloads of the `voicechat:*` custom payload channels.
//!
//! These travel inside the Minecraft connection. The channel name says which payload it is;
//! [`TcpPacket::decode`] picks the right one from the channel name.

use hp_netbuf::{Reader, Uuid, Writer};

use crate::crypto::{VoiceSecret, SECRET_SIZE};
use crate::{
    enc, Error, Result, MAX_CREATE_GROUP_PASSWORD_LENGTH, MAX_GROUP_NAME_LENGTH, MAX_GROUP_PASSWORD_LENGTH,
    MAX_MTU_SIZE, MIN_MTU_SIZE,
};

/// Channel names.
pub mod channel {
    /// Client asks for its secret.
    pub const REQUEST_SECRET: &str = "voicechat:request_secret";
    /// Server sends the secret and the voice settings.
    pub const SECRET: &str = "voicechat:secret";
    /// Client reports muted / disabled.
    pub const CLIENT_STATE: &str = "voicechat:client_state";
    /// One player state.
    pub const STATE: &str = "voicechat:state";
    /// All player states.
    pub const STATES: &str = "voicechat:states";
    /// A player state to forget.
    pub const REMOVE_STATE: &str = "voicechat:remove_state";
    /// A group appeared.
    pub const ADD_GROUP: &str = "voicechat:add_group";
    /// A group disappeared.
    pub const REMOVE_GROUP: &str = "voicechat:remove_group";
    /// Client joins a group.
    pub const SET_GROUP: &str = "voicechat:set_group";
    /// Client creates a group.
    pub const CREATE_GROUP: &str = "voicechat:create_group";
    /// Client leaves its group.
    pub const LEAVE_GROUP: &str = "voicechat:leave_group";
    /// Server confirms the client's group.
    pub const JOINED_GROUP: &str = "voicechat:joined_group";
    /// A volume category appeared.
    pub const ADD_CATEGORY: &str = "voicechat:add_category";
    /// A volume category disappeared.
    pub const REMOVE_CATEGORY: &str = "voicechat:remove_category";

    /// Every channel, for registering them all at once.
    pub const ALL: [&str; 14] = [
        REQUEST_SECRET,
        SECRET,
        CLIENT_STATE,
        STATE,
        STATES,
        REMOVE_STATE,
        ADD_GROUP,
        REMOVE_GROUP,
        SET_GROUP,
        CREATE_GROUP,
        LEAVE_GROUP,
        JOINED_GROUP,
        ADD_CATEGORY,
        REMOVE_CATEGORY,
    ];
}

/// Who sends a payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Client to server.
    ToServer,
    /// Server to client.
    ToClient,
}

/// Opus application mode chosen by the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Codec {
    /// Speech (default).
    #[default]
    Voip,
    /// Music and general audio.
    Audio,
    /// Lowest latency.
    RestrictedLowDelay,
}

impl Codec {
    /// Index on the wire.
    pub fn index(self) -> u8 {
        match self {
            Codec::Voip => 0,
            Codec::Audio => 1,
            Codec::RestrictedLowDelay => 2,
        }
    }

    /// From the index on the wire.
    pub fn from_index(i: u8) -> Result<Self> {
        match i {
            0 => Ok(Codec::Voip),
            1 => Ok(Codec::Audio),
            2 => Ok(Codec::RestrictedLowDelay),
            other => Err(Error::UnknownCodec(other)),
        }
    }
}

/// Kind of group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GroupType {
    /// Members hear each other only.
    #[default]
    Normal,
    /// Members also hear players nearby.
    Open,
    /// Members hear each other only, and nearby players do not hear them.
    Isolated,
}

impl GroupType {
    /// Value on the wire.
    pub fn to_i16(self) -> i16 {
        match self {
            GroupType::Normal => 0,
            GroupType::Open => 1,
            GroupType::Isolated => 2,
        }
    }

    /// From the wire; unknown values mean [`GroupType::Normal`], as in the reference.
    pub fn from_i16(v: i16) -> Self {
        match v {
            1 => GroupType::Open,
            2 => GroupType::Isolated,
            _ => GroupType::Normal,
        }
    }
}

/// Voice state of one player, as the server sees it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlayerState {
    /// Player UUID.
    pub uuid: Uuid,
    /// Player name (at most 256 characters).
    pub name: String,
    /// Muted by the player.
    pub muted: bool,
    /// Muted by the server.
    pub force_muted: bool,
    /// Voice disabled by the player.
    pub disabled: bool,
    /// Voice disabled by the server.
    pub force_disabled: bool,
    /// Not connected to the voice server.
    pub disconnected: bool,
    /// Current group.
    pub group: Option<Uuid>,
}

impl PlayerState {
    const MUTED: u8 = 1 << 0;
    const FORCE_MUTED: u8 = 1 << 1;
    const DISABLED: u8 = 1 << 2;
    const FORCE_DISABLED: u8 = 1 << 3;
    const DISCONNECTED: u8 = 1 << 4;
    const HAS_GROUP: u8 = 1 << 5;

    /// Muted by the player or by the server.
    pub fn is_muted(&self) -> bool {
        self.muted || self.force_muted
    }

    /// Disabled by the player or by the server.
    pub fn is_disabled(&self) -> bool {
        self.disabled || self.force_disabled
    }

    fn read(r: &mut Reader<'_>) -> Result<Self> {
        let flags = r.u8()?;
        let uuid = r.uuid()?;
        let name = r.mc_string(256)?;
        let group = if flags & Self::HAS_GROUP != 0 { Some(r.uuid()?) } else { None };
        Ok(PlayerState {
            uuid,
            name,
            muted: flags & Self::MUTED != 0,
            force_muted: flags & Self::FORCE_MUTED != 0,
            disabled: flags & Self::DISABLED != 0,
            force_disabled: flags & Self::FORCE_DISABLED != 0,
            disconnected: flags & Self::DISCONNECTED != 0,
            group,
        })
    }

    fn write(&self, w: &mut Writer) -> Result<()> {
        let mut flags = 0u8;
        for (on, bit) in [
            (self.muted, Self::MUTED),
            (self.force_muted, Self::FORCE_MUTED),
            (self.disabled, Self::DISABLED),
            (self.force_disabled, Self::FORCE_DISABLED),
            (self.disconnected, Self::DISCONNECTED),
            (self.group.is_some(), Self::HAS_GROUP),
        ] {
            if on {
                flags |= bit;
            }
        }
        w.u8(flags).uuid(self.uuid);
        enc(w.mc_string(&self.name, 256), "player name longer than 256 characters")?;
        if let Some(g) = self.group {
            w.uuid(g);
        }
        Ok(())
    }
}

/// A group, as the client sees it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClientGroup {
    /// Group id.
    pub id: Uuid,
    /// Name (at most 24 characters).
    pub name: String,
    /// Joining needs a password.
    pub has_password: bool,
    /// Survives when empty.
    pub persistent: bool,
    /// Not listed.
    pub hidden: bool,
    /// Kind of group.
    pub kind: GroupType,
}

impl ClientGroup {
    fn read(r: &mut Reader<'_>) -> Result<Self> {
        Ok(ClientGroup {
            id: r.uuid()?,
            name: r.mc_string(MAX_GROUP_NAME_LENGTH)?,
            has_password: r.bool()?,
            persistent: r.bool()?,
            hidden: r.bool()?,
            kind: GroupType::from_i16(r.i16()?),
        })
    }

    fn write(&self, w: &mut Writer) -> Result<()> {
        w.uuid(self.id);
        enc(w.mc_string(&self.name, MAX_GROUP_NAME_LENGTH), "group name longer than 24 characters")?;
        w.bool(self.has_password).bool(self.persistent).bool(self.hidden).i16(self.kind.to_i16());
        Ok(())
    }
}

/// A 16 × 16 icon, indexed `[x][y]`. Pixel format: ARGB integers (to be confirmed).
pub type CategoryIcon = [[i32; 16]; 16];

/// A volume category (a slider in the client's volume settings).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VolumeCategory {
    /// Id: `a-z` and `_`, 1 to 16 characters.
    pub id: String,
    /// Display name (at most 16 characters).
    pub name: String,
    /// Translation key of the name.
    pub name_translation_key: Option<String>,
    /// Description.
    pub description: Option<String>,
    /// Translation key of the description.
    pub description_translation_key: Option<String>,
    /// Icon.
    pub icon: Option<Box<CategoryIcon>>,
    /// Parent category id.
    pub parent: Option<String>,
}

impl VolumeCategory {
    /// True if `id` is a valid category id.
    pub fn is_valid_id(id: &str) -> bool {
        (1..=16).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
    }

    fn read(r: &mut Reader<'_>) -> Result<Self> {
        fn opt(r: &mut Reader<'_>, max: usize) -> Result<Option<String>> {
            Ok(if r.bool()? { Some(r.mc_string(max)?) } else { None })
        }
        let id = r.mc_string(16)?;
        let name = r.mc_string(16)?;
        let name_translation_key = opt(r, 256)?;
        let description = opt(r, 256)?;
        let description_translation_key = opt(r, 256)?;
        let icon = if r.bool()? {
            let mut icon = Box::new([[0i32; 16]; 16]);
            for column in icon.iter_mut() {
                for pixel in column.iter_mut() {
                    *pixel = r.i32()?;
                }
            }
            Some(icon)
        } else {
            None
        };
        let parent = opt(r, 16)?;
        if !Self::is_valid_id(&id) || parent.as_deref().is_some_and(|p| !Self::is_valid_id(p)) {
            return Err(Error::Decode(hp_netbuf::Error::Invalid("volume category id")));
        }
        Ok(VolumeCategory { id, name, name_translation_key, description, description_translation_key, icon, parent })
    }

    fn write(&self, w: &mut Writer) -> Result<()> {
        fn opt(w: &mut Writer, s: &Option<String>, max: usize) -> Result<()> {
            w.bool(s.is_some());
            if let Some(s) = s {
                enc(w.mc_string(s, max), "volume category text too long")?;
            }
            Ok(())
        }
        if !Self::is_valid_id(&self.id) || self.parent.as_deref().is_some_and(|p| !Self::is_valid_id(p)) {
            return Err(Error::Encode("volume category id must be 1-16 characters of a-z and _"));
        }
        enc(w.mc_string(&self.id, 16), "category id")?;
        enc(w.mc_string(&self.name, 16), "category name longer than 16 characters")?;
        opt(w, &self.name_translation_key, 256)?;
        opt(w, &self.description, 256)?;
        opt(w, &self.description_translation_key, 256)?;
        w.bool(self.icon.is_some());
        if let Some(icon) = &self.icon {
            for column in icon.iter() {
                for pixel in column {
                    w.i32(*pixel);
                }
            }
        }
        opt(w, &self.parent, 16)
    }
}

/// Contents of `voicechat:secret`.
#[derive(Debug, Clone, PartialEq)]
pub struct SecretInfo {
    /// Key for the UDP traffic.
    pub secret: VoiceSecret,
    /// Identifies this client's UDP connection.
    pub connection_id: Uuid,
    /// UDP port of the voice server.
    pub port: i32,
    /// UUID of the player.
    pub player: Uuid,
    /// Opus mode.
    pub codec: Codec,
    /// Largest packet size, clamped to 512..=2048 on read.
    pub mtu: i32,
    /// Proximity distance.
    pub distance: f64,
    /// Keep-alive interval, in milliseconds.
    pub keep_alive_ms: i32,
    /// Groups allowed.
    pub groups_enabled: bool,
    /// Host for the UDP connection: empty (same host as the game), `host`, `host:port` or `port`.
    pub voice_host: String,
    /// Recording allowed.
    pub allow_recording: bool,
}

/// One `voicechat:*` payload.
#[derive(Debug, Clone, PartialEq)]
pub enum TcpPacket {
    /// `request_secret` (to server).
    RequestSecret {
        /// The client's compatibility version.
        compatibility_version: i32,
    },
    /// `secret` (to client).
    Secret(Box<SecretInfo>),
    /// `client_state` (to server).
    ClientState {
        /// Muted.
        muted: bool,
        /// Voice disabled.
        disabled: bool,
    },
    /// `state` (to client).
    State(PlayerState),
    /// `states` (to client).
    States(Vec<PlayerState>),
    /// `remove_state` (to client).
    RemoveState(Uuid),
    /// `add_group` (to client).
    AddGroup(ClientGroup),
    /// `remove_group` (to client).
    RemoveGroup(Uuid),
    /// `set_group` (to server): join a group.
    SetGroup {
        /// Group id.
        group: Uuid,
        /// Password, if any.
        password: Option<String>,
    },
    /// `create_group` (to server).
    CreateGroup {
        /// Name.
        name: String,
        /// Password, if any.
        password: Option<String>,
        /// Kind.
        kind: GroupType,
    },
    /// `leave_group` (to server).
    LeaveGroup,
    /// `joined_group` (to client).
    JoinedGroup {
        /// The group now joined, if any.
        group: Option<Uuid>,
        /// The password was wrong.
        wrong_password: bool,
    },
    /// `add_category` (to client).
    AddCategory(VolumeCategory),
    /// `remove_category` (to client).
    RemoveCategory(String),
}

impl TcpPacket {
    /// The channel this payload travels on.
    pub fn channel(&self) -> &'static str {
        use channel::*;
        match self {
            TcpPacket::RequestSecret { .. } => REQUEST_SECRET,
            TcpPacket::Secret(_) => SECRET,
            TcpPacket::ClientState { .. } => CLIENT_STATE,
            TcpPacket::State(_) => STATE,
            TcpPacket::States(_) => STATES,
            TcpPacket::RemoveState(_) => REMOVE_STATE,
            TcpPacket::AddGroup(_) => ADD_GROUP,
            TcpPacket::RemoveGroup(_) => REMOVE_GROUP,
            TcpPacket::SetGroup { .. } => SET_GROUP,
            TcpPacket::CreateGroup { .. } => CREATE_GROUP,
            TcpPacket::LeaveGroup => LEAVE_GROUP,
            TcpPacket::JoinedGroup { .. } => JOINED_GROUP,
            TcpPacket::AddCategory(_) => ADD_CATEGORY,
            TcpPacket::RemoveCategory(_) => REMOVE_CATEGORY,
        }
    }

    /// Who sends this payload.
    pub fn direction(&self) -> Direction {
        match self {
            TcpPacket::RequestSecret { .. }
            | TcpPacket::ClientState { .. }
            | TcpPacket::SetGroup { .. }
            | TcpPacket::CreateGroup { .. }
            | TcpPacket::LeaveGroup => Direction::ToServer,
            _ => Direction::ToClient,
        }
    }

    /// Payload bytes (without the channel name).
    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut w = Writer::with_capacity(64);
        match self {
            TcpPacket::RequestSecret { compatibility_version } => {
                w.i32(*compatibility_version);
            }
            TcpPacket::Secret(s) => {
                w.bytes(s.secret.as_bytes())
                    .uuid(s.connection_id)
                    .i32(s.port)
                    .uuid(s.player)
                    .u8(s.codec.index())
                    .i32(s.mtu)
                    .f64(s.distance)
                    .i32(s.keep_alive_ms)
                    .bool(s.groups_enabled);
                enc(w.mc_string(&s.voice_host, 32767), "voice host too long")?;
                w.bool(s.allow_recording);
            }
            TcpPacket::ClientState { muted, disabled } => {
                w.bool(*muted).bool(*disabled);
            }
            TcpPacket::State(state) => state.write(&mut w)?,
            TcpPacket::States(states) => {
                let n = i32::try_from(states.len()).map_err(|_| Error::Encode("too many states"))?;
                w.i32(n);
                for s in states {
                    s.write(&mut w)?;
                }
            }
            TcpPacket::RemoveState(id) | TcpPacket::RemoveGroup(id) => {
                w.uuid(*id);
            }
            TcpPacket::AddGroup(g) => g.write(&mut w)?,
            TcpPacket::SetGroup { group, password } => {
                w.uuid(*group).bool(password.is_some());
                if let Some(p) = password {
                    enc(w.mc_string(p, MAX_GROUP_PASSWORD_LENGTH), "password longer than 256 characters")?;
                }
            }
            TcpPacket::CreateGroup { name, password, kind } => {
                enc(w.mc_string(name, MAX_GROUP_NAME_LENGTH), "group name longer than 24 characters")?;
                w.bool(password.is_some());
                if let Some(p) = password {
                    if p.encode_utf16().count() > MAX_CREATE_GROUP_PASSWORD_LENGTH {
                        return Err(Error::Encode("new group password longer than 24 characters"));
                    }
                    enc(w.mc_string(p, MAX_GROUP_PASSWORD_LENGTH), "password")?;
                }
                w.i16(kind.to_i16());
            }
            TcpPacket::LeaveGroup => {}
            TcpPacket::JoinedGroup { group, wrong_password } => {
                w.bool(group.is_some());
                if let Some(g) = group {
                    w.uuid(*g);
                }
                w.bool(*wrong_password);
            }
            TcpPacket::AddCategory(c) => c.write(&mut w)?,
            TcpPacket::RemoveCategory(id) => {
                enc(w.mc_string(id, 16), "category id longer than 16 characters")?;
            }
        }
        Ok(w.into_vec())
    }

    /// Decodes the payload of `channel`. Extra bytes at the end are ignored, as in the reference.
    pub fn decode(channel_name: &str, payload: &[u8]) -> Result<Self> {
        use channel::*;
        let mut r = Reader::new(payload);
        let p = match channel_name {
            REQUEST_SECRET => TcpPacket::RequestSecret { compatibility_version: r.i32()? },
            SECRET => {
                let mut key = [0u8; SECRET_SIZE];
                key.copy_from_slice(r.take(SECRET_SIZE)?);
                TcpPacket::Secret(Box::new(SecretInfo {
                    secret: VoiceSecret::from_bytes(key),
                    connection_id: r.uuid()?,
                    port: r.i32()?,
                    player: r.uuid()?,
                    codec: Codec::from_index(r.u8()?)?,
                    mtu: r.i32()?.clamp(MIN_MTU_SIZE, MAX_MTU_SIZE),
                    distance: r.f64()?,
                    keep_alive_ms: r.i32()?,
                    groups_enabled: r.bool()?,
                    voice_host: r.mc_string(32767)?,
                    allow_recording: r.bool()?,
                }))
            }
            CLIENT_STATE => TcpPacket::ClientState { muted: r.bool()?, disabled: r.bool()? },
            STATE => TcpPacket::State(PlayerState::read(&mut r)?),
            STATES => {
                let count = r.i32()?;
                if count < 0 {
                    return Err(Error::Decode(hp_netbuf::Error::NegativeLength(count)));
                }
                // A state takes at least 18 bytes: never pre-allocate more than the input can hold.
                let mut states = Vec::with_capacity((count as usize).min(r.remaining() / 18));
                for _ in 0..count {
                    states.push(PlayerState::read(&mut r)?);
                }
                TcpPacket::States(states)
            }
            REMOVE_STATE => TcpPacket::RemoveState(r.uuid()?),
            ADD_GROUP => TcpPacket::AddGroup(ClientGroup::read(&mut r)?),
            REMOVE_GROUP => TcpPacket::RemoveGroup(r.uuid()?),
            SET_GROUP => {
                let group = r.uuid()?;
                let password = if r.bool()? { Some(r.mc_string(MAX_GROUP_PASSWORD_LENGTH)?) } else { None };
                TcpPacket::SetGroup { group, password }
            }
            CREATE_GROUP => {
                let name = r.mc_string(MAX_GROUP_NAME_LENGTH)?;
                let password = if r.bool()? { Some(r.mc_string(MAX_GROUP_PASSWORD_LENGTH)?) } else { None };
                TcpPacket::CreateGroup { name, password, kind: GroupType::from_i16(r.i16()?) }
            }
            LEAVE_GROUP => TcpPacket::LeaveGroup,
            JOINED_GROUP => {
                let group = if r.bool()? { Some(r.uuid()?) } else { None };
                TcpPacket::JoinedGroup { group, wrong_password: r.bool()? }
            }
            ADD_CATEGORY => TcpPacket::AddCategory(VolumeCategory::read(&mut r)?),
            REMOVE_CATEGORY => TcpPacket::RemoveCategory(r.mc_string(16)?),
            other => return Err(Error::UnknownChannel(other.to_owned())),
        };
        Ok(p)
    }
}

/// True if a group name is acceptable: 1 to 24 characters, no control character,
/// not starting with whitespace.
pub fn is_valid_group_name(name: &str) -> bool {
    let n = name.chars().count();
    let first_ok = name.chars().next().is_some_and(|c| !c.is_whitespace() && !c.is_control());
    (1..=MAX_GROUP_NAME_LENGTH).contains(&n) && first_ok && !name.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn round_trip(p: TcpPacket) {
        let bytes = p.encode().unwrap();
        let back = TcpPacket::decode(p.channel(), &bytes).unwrap();
        assert_eq!(back, p);
    }

    fn uuid(n: u128) -> Uuid {
        Uuid(n)
    }

    #[test]
    fn request_secret_layout() {
        let p = TcpPacket::RequestSecret { compatibility_version: crate::COMPATIBILITY_VERSION };
        assert_eq!(p.encode().unwrap(), vec![0, 0, 0, 21]);
        assert_eq!(p.direction(), Direction::ToServer);
        round_trip(p);
    }

    #[test]
    fn secret_layout_and_mtu_clamp() {
        let info = SecretInfo {
            secret: VoiceSecret::from_bytes([7; 16]),
            connection_id: uuid(1),
            port: 24454,
            player: uuid(2),
            codec: Codec::Audio,
            mtu: 1275,
            distance: 48.0,
            keep_alive_ms: 1000,
            groups_enabled: true,
            voice_host: String::new(),
            allow_recording: false,
        };
        let p = TcpPacket::Secret(Box::new(info.clone()));
        let bytes = p.encode().unwrap();
        // secret 16 + uuid 16 + port 4 + uuid 16 + codec 1 + mtu 4 + distance 8 + keepalive 4
        // + groups 1 + empty string 1 + recording 1
        assert_eq!(bytes.len(), 72);
        assert_eq!(&bytes[..16], &[7; 16]);
        assert_eq!(bytes[52], 1, "codec index");
        round_trip(p);

        let mut big = info;
        big.mtu = 9000;
        let bytes = TcpPacket::Secret(Box::new(big)).encode().unwrap();
        match TcpPacket::decode(channel::SECRET, &bytes).unwrap() {
            TcpPacket::Secret(s) => assert_eq!(s.mtu, MAX_MTU_SIZE),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn player_state_flags() {
        let s = PlayerState {
            uuid: uuid(3),
            name: "Steve".into(),
            muted: true,
            disconnected: true,
            group: Some(uuid(9)),
            ..Default::default()
        };
        let bytes = TcpPacket::State(s.clone()).encode().unwrap();
        assert_eq!(bytes[0], 0b0011_0001);
        round_trip(TcpPacket::State(s.clone()));
        round_trip(TcpPacket::States(vec![s.clone(), PlayerState { group: None, ..s }]));
    }

    #[test]
    fn group_packets() {
        round_trip(TcpPacket::AddGroup(ClientGroup {
            id: uuid(5),
            name: "Équipe".into(),
            has_password: true,
            persistent: false,
            hidden: true,
            kind: GroupType::Isolated,
        }));
        round_trip(TcpPacket::SetGroup { group: uuid(5), password: Some("pw".into()) });
        round_trip(TcpPacket::SetGroup { group: uuid(5), password: None });
        round_trip(TcpPacket::CreateGroup { name: "Base".into(), password: None, kind: GroupType::Open });
        round_trip(TcpPacket::LeaveGroup);
        round_trip(TcpPacket::JoinedGroup { group: None, wrong_password: true });
        round_trip(TcpPacket::RemoveGroup(uuid(5)));
        assert_eq!(GroupType::from_i16(42), GroupType::Normal);
        assert!(TcpPacket::CreateGroup { name: "x".repeat(25), password: None, kind: GroupType::Normal }
            .encode()
            .is_err());
    }

    #[test]
    fn categories() {
        let mut icon = Box::new([[0i32; 16]; 16]);
        icon[3][4] = 0x7f00ff00;
        round_trip(TcpPacket::AddCategory(VolumeCategory {
            id: "music_box".into(),
            name: "Music".into(),
            description: Some("Jukebox addons".into()),
            icon: Some(icon),
            parent: Some("addons".into()),
            ..Default::default()
        }));
        round_trip(TcpPacket::RemoveCategory("music_box".into()));
        assert!(TcpPacket::AddCategory(VolumeCategory { id: "Bad-Id".into(), ..Default::default() })
            .encode()
            .is_err());
    }

    #[test]
    fn unknown_channel_and_truncation() {
        assert!(matches!(TcpPacket::decode("minecraft:brand", &[]), Err(Error::UnknownChannel(_))));
        assert!(TcpPacket::decode(channel::SECRET, &[0; 20]).is_err());
        assert!(TcpPacket::decode(channel::STATES, &[0x7f, 0xff, 0xff, 0xff]).is_err());
    }

    #[test]
    fn group_name_rules() {
        assert!(is_valid_group_name("Base 1"));
        assert!(!is_valid_group_name(" Base"));
        assert!(!is_valid_group_name(""));
        assert!(!is_valid_group_name(&"a".repeat(25)));
        assert!(!is_valid_group_name("a\nb"));
    }
}
