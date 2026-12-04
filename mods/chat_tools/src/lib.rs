//! Chat Tools: better chat for Horizon (Chat Tools-like).
//!
//! * A `[HH:mm]` timestamp before each message.
//! * Click a message to copy its text (vanilla's copy-to-clipboard click action).
//! * Your name in a message: the line turns gold and a sound plays.
//! * Filters: hide or rewrite messages matching a text or a regular expression.
//!
//! Client-side only: works on any server.
//! The logic lives in the `hp-chat` core crate (core/chat).

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use hp_chat::filter::{ChatFilter, FilterRule};
use hp_chat::localtime::system_utc_offset;
use hp_chat::mention::MentionMatcher;
use hp_chat::strip_formatting;
use hp_chat::timestamp::{LocalTime, Pattern};
use mod_api::text::{TextClick, TextStyle};
use mod_api::{self, ClientChatReceivedEvent, ClientHost, Flow, Hooks, SoundPlay, Text};

/// Settings. Fixed defaults for now; they move to the mod's config page next.
struct Settings {
    timestamp: Option<Pattern>,
    copy_on_click: bool,
    mention_sound: Option<&'static str>,
    filters: Vec<FilterRule>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            timestamp: Some(Pattern::parse("[HH:mm] ")),
            copy_on_click: true,
            mention_sound: Some("minecraft:block.note_block.pling"),
            filters: Vec::new(),
        }
    }
}

struct State {
    settings: Settings,
    filter: ChatFilter,
    /// Name the mention matcher was built for, to rebuild it when the player changes.
    matcher_for: Option<String>,
    matcher: MentionMatcher,
    /// (when it was read, UTC offset in seconds).
    utc_offset: Option<(i64, i32)>,
}

struct Mod {
    state: Mutex<State>,
}

impl Default for Mod {
    fn default() -> Self {
        let settings = Settings::default();
        let (filter, _errors) = ChatFilter::compile(&settings.filters);
        Mod {
            state: Mutex::new(State {
                settings,
                filter,
                matcher_for: None,
                matcher: MentionMatcher::new::<&str>(&[], false),
                utc_offset: None,
            }),
        }
    }
}

/// Local time of day: the UTC clock plus the system's time-zone offset, read from the
/// system's TZif file and refreshed at most once a minute.
fn local_time(cache: &mut Option<(i64, i32)>) -> LocalTime {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let offset = match *cache {
        Some((at, off)) if now - at < 60 => off,
        _ => {
            let off = system_utc_offset(now);
            *cache = Some((now, off));
            off
        }
    };
    hp_chat::localtime::local_time(now, offset)
}

fn styled(text: Text, colour: Option<&str>, click: Option<TextClick>) -> Text {
    let mut style = TextStyle::default();
    style.color = colour.map(str::to_owned);
    style.click = click;
    text.with_style(style)
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn client_chat_received(&self, host: &mut dyn ClientHost, event: &mut ClientChatReceivedEvent<'_>) -> Flow {
        if event.overlay {
            // Action-bar messages are left alone.
            return Flow::Continue;
        }
        let Ok(mut state) = self.state.lock() else { return Flow::Continue };
        let Ok(plain) = host.text_string(event.message) else { return Flow::Continue };
        let plain = strip_formatting(&plain);

        // Filters: hide, or replace the whole line with the rewritten text.
        let outcome = state.filter.apply(&plain);
        if outcome.hidden {
            event.cancelled = true;
            return Flow::Cancel;
        }
        let rewritten = match outcome.text {
            std::borrow::Cow::Owned(s) => Some(s),
            std::borrow::Cow::Borrowed(_) => None,
        };
        let highlight = outcome.highlight;

        // Mentions of the local player's name (not in their own messages).
        let me = host.local_player();
        let my_name = me.and_then(|p| p.name(host));
        if state.matcher_for != my_name {
            state.matcher = MentionMatcher::new(&my_name.iter().map(String::as_str).collect::<Vec<_>>(), false);
            state.matcher_for = my_name.clone();
        }
        let from_me = me.is_some_and(|p| p.uuid() == event.sender && event.sender != 0);
        let mentioned = !from_me && state.matcher.is_mentioned(&plain);

        let body = match rewritten {
            Some(s) => Text::literal(s),
            None => std::mem::take(event.message),
        };
        let colour = if mentioned {
            Some("gold".to_owned())
        } else {
            highlight.map(|rgb| format!("#{rgb:06X}"))
        };
        let click = state.settings.copy_on_click.then(|| TextClick::CopyToClipboard(plain.clone()));
        let mut line = Text::literal("");
        if state.settings.timestamp.is_some() {
            let now = local_time(&mut state.utc_offset);
            if let Some(pattern) = &state.settings.timestamp {
                line = line.append(styled(Text::literal(pattern.format(now)), Some("gray"), None));
            }
        }
        line = line.append(styled(Text::literal(""), colour.as_deref(), None).append(body));
        *event.message = styled(line, None, click);

        if mentioned {
            if let Some(sound) = state.settings.mention_sound {
                let _ = host.play_local_sound(&SoundPlay::ui(sound), 0);
            }
        }
        Flow::Continue
    }
}
