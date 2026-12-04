//! Chat Heads: the head of the player who wrote a chat message, at the start of its line.
//!
//! The head is a player object in the message's text (the game's own `object` text
//! component), so the game draws it with the player's skin like any other text, and it stays
//! in the chat history. The sender is the signed message's author; for chat that the server
//! sends as plain system text (`<Steve> hi`, `[Admin] Steve: hi`), the first words are matched
//! against the names in the tab list.
//!
//! Settings: `config/chat_heads-client.toml` (system text detection, hat layer), reloaded
//! when saved. Client-side only; the head is added to this client's copy of the message.

use std::sync::Mutex;

use hp_chat_heads::sender_in;
use mod_api::text::{TextContent, TextObject, TextProfile};
use mod_api::{
    self, ClientChatReceivedEvent, ClientHost, Config, ConfigKind, ConfigLoadingEvent, ConfigReloadingEvent, Flow,
    HostSide, Hooks, RegisterConfigsEvent, Text,
};

const MOD_ID: &str = "chat_heads";

const DEFAULT_CONFIG: &str = "\
# Chat Heads (chat_heads). Saved changes apply in game within a second.

# Also find the writer of chat the server sends as plain text (<Steve> hi): true or false.
detect_in_system_messages = true

# Draw the skin's hat layer on the head: true or false.
hat = true
";

#[derive(Clone, Copy)]
struct Settings {
    detect_in_system: bool,
    hat: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { detect_in_system: true, hat: true }
    }
}

fn parse_settings(text: &str) -> Settings {
    let mut s = Settings::default();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim().trim_matches('"').trim();
        match key.trim() {
            "detect_in_system_messages" => s.detect_in_system = value != "false",
            "hat" => s.hat = value != "false",
            _ => {}
        }
    }
    s
}

/// A player head as text.
fn head(uuid: u128, name: Option<String>, hat: bool) -> Text {
    let mut profile = TextProfile::default();
    profile.name = name;
    profile.id = Some([(uuid >> 64) as u64, uuid as u64]);
    Text::new(TextContent::Object(TextObject::Player { profile, hat, fallback: None }))
}

#[derive(Default)]
struct Mod {
    settings: Mutex<Settings>,
}

impl Mod {
    fn load_settings(&self, mod_id: &str, text: &str) {
        if mod_id == MOD_ID {
            if let Ok(mut s) = self.settings.lock() {
                *s = parse_settings(text);
            }
        }
    }
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register_configs(&self, _host: HostSide, event: &mut RegisterConfigsEvent<'_>) {
        event.configs.push(Config::new(MOD_ID, ConfigKind::Client, DEFAULT_CONFIG));
    }

    fn config_loading(&self, _host: HostSide, event: &mut ConfigLoadingEvent<'_>) {
        self.load_settings(&event.config.mod_id, &event.config.text);
    }

    fn config_reloading(&self, _host: HostSide, event: &mut ConfigReloadingEvent<'_>) {
        self.load_settings(&event.config.mod_id, &event.config.text);
    }

    fn client_chat_received(&self, host: &mut dyn ClientHost, event: &mut ClientChatReceivedEvent<'_>) -> Flow {
        if event.overlay {
            return Flow::Continue;
        }
        let settings = self.settings.lock().map(|s| *s).unwrap_or_default();
        let list = host.client_session().client_tab_list();
        let entries = list.as_ref().map_or(&[][..], |l| &l.entries[..]);
        // The signed author, else a name at the start of plain system text.
        let sender = if event.sender != 0 && !event.system {
            let name = entries.iter().find(|e| e.uuid == event.sender).map(|e| e.name.clone());
            Some((event.sender, name))
        } else if settings.detect_in_system {
            let Ok(plain) = host.text_string(event.message) else { return Flow::Continue };
            let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
            sender_in(&plain, &names).map(|i| (entries[i].uuid, Some(entries[i].name.clone())))
        } else {
            None
        };
        let Some((uuid, name)) = sender else { return Flow::Continue };
        let body = std::mem::take(event.message);
        *event.message = Text::literal("").append(head(uuid, name, settings.hat)).append(Text::literal(" ")).append(body);
        Flow::Continue
    }
}
