//! Tab Info: a better Tab list for Horizon (Better Tab Info-like).
//!
//! While the player-list key is held, the vanilla list is replaced by one that shows:
//! * each player's ping in milliseconds, coloured;
//! * up to 4 columns of 20 rows (80 players, what the server sends at most);
//! * a footer with the server's TPS and your own ping.
//! It also works in single player.
//!
//! TPS: each time the server sends the world time (`minecraft:set_time`, once per second at
//! 20 TPS), the mod reads the world time after the game applied it and compares how many
//! ticks passed with the real time that passed. No server mod is needed.
//!
//! The player-list key is followed through `key_mapping_pre` (whatever key it is bound to):
//! the game's `mapping` query answers only for movement, attack and use.
//!
//! Each name is drawn as the server formats it (team colours, prefixes) after the player's
//! head, a player object in rich text (`gui_paint`). The names are laid out again only when
//! the list changes, so an open list does not rebuild them every frame.
//! Client-side only.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use hp_tab_info::{footer, ping_color, TabView, TpsEstimator};
use mod_api::text::{TextContent, TextObject, TextProfile};
use mod_api::{
    self, ClientHost, ClientPacketEvent, ClientTabListEntry, ClientTickPostEvent, Flow, GameMode, GuiDraw,
    GuiLayerPreEvent, Hooks, KeyMappingPreEvent, Text,
};

const TAB_LAYER: &str = "minecraft:tab_list";
const PLAYER_LIST_KEY: &str = "key.playerlist";
const MAX_COLUMNS: usize = 4;
const MAX_ROWS: usize = 20;
const ROW_H: f32 = 9.0;
const PAD: f32 = 2.0;
/// Top of the list, in GUI pixels.
const TOP: f32 = 10.0;

struct State {
    tps: TpsEstimator,
    time_packet_pending: bool,
}

/// The names laid out for one state of the list.
struct Names {
    /// What they were made from: each entry's UUID, display name and game mode, and the
    /// screen width.
    source: Vec<(u128, Text, GameMode)>,
    width: f32,
    cell_w: f32,
    /// Head and name of each shown entry, ready to paint.
    draws: Vec<GuiDraw>,
}

/// A player's head as text.
fn head(uuid: u128) -> Text {
    let mut profile = TextProfile::default();
    profile.id = Some([(uuid >> 64) as u64, uuid as u64]);
    Text::new(TextContent::Object(TextObject::Player { profile, hat: true, fallback: None }))
}

fn same_source(names: &Names, entries: &[ClientTabListEntry], width: f32) -> bool {
    names.width == width
        && names.source.len() == entries.len()
        && names.source.iter().zip(entries).all(|((u, d, g), e)| *u == e.uuid && *g == e.game_mode && d == &e.display)
}

/// Width of a head and the space after it.
const HEAD_W: f32 = 10.0;

struct Mod {
    started: Instant,
    state: Mutex<State>,
    /// The player-list key is held.
    list_key_held: AtomicBool,
    names: Mutex<Option<Names>>,
}

impl Default for Mod {
    fn default() -> Self {
        Mod {
            started: Instant::now(),
            state: Mutex::new(State { tps: TpsEstimator::default(), time_packet_pending: false }),
            list_key_held: AtomicBool::new(false),
            names: Mutex::new(None),
        }
    }
}

impl Mod {
    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }
}

/// `123ms`, or `?` for an unknown ping, written into `buf` without allocating.
fn ping_label(latency: i32, buf: &mut [u8; 16]) -> &str {
    use std::io::Write;
    if latency < 0 {
        return "?";
    }
    let mut cursor = std::io::Cursor::new(&mut buf[..]);
    let _ = write!(cursor, "{latency}ms");
    let len = usize::try_from(cursor.position()).unwrap_or(0);
    std::str::from_utf8(&buf[..len]).unwrap_or("?")
}

fn opaque(rgb: u32) -> u32 {
    0xFF00_0000 | rgb
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn key_mapping_pre(&self, _host: &mut dyn ClientHost, event: &mut KeyMappingPreEvent<'_>) -> Flow {
        if event.mapping == PLAYER_LIST_KEY {
            self.list_key_held.store(event.pressed, Ordering::Relaxed);
        }
        Flow::Continue
    }

    fn client_packet(&self, _host: &mut dyn ClientHost, event: &mut ClientPacketEvent<'_>) {
        if event.packet.id.to_string() == "minecraft:set_time" {
            if let Ok(mut s) = self.state.lock() {
                s.time_packet_pending = true;
            }
        }
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        let Ok(mut s) = self.state.lock() else { return };
        if !s.time_packet_pending {
            return;
        }
        s.time_packet_pending = false;
        let game_time = host.local_player().and_then(|p| p.entity().level(&*host)).and_then(|l| l.game_time(&*host));
        if let Some(t) = game_time {
            let now = self.now_ms();
            s.tps.on_time_update(now, t);
        }
    }

    fn gui_layer_pre(&self, host: &dyn ClientHost, event: &mut GuiLayerPreEvent<'_>) -> Flow {
        if event.layer != TAB_LAYER {
            return Flow::Continue;
        }
        // As vanilla: only while playing. A release made with a screen open is not reported, so
        // the key counts as let go there.
        if !host.playing() {
            self.list_key_held.store(false, Ordering::Relaxed);
            return Flow::Continue;
        }
        if !self.list_key_held.load(Ordering::Relaxed) {
            return Flow::Continue;
        }
        let Some(list) = host.client_session().client_tab_list() else { return Flow::Continue };
        let tps = self.state.lock().ok().and_then(|s| s.tps.tps(self.now_ms()));
        let own_ping = host.client_session().client_latency().map(|p| p as i32);

        let draw = &mut *event.draw;
        let [w, _h] = draw.size();
        let view = TabView::new(list.entries.len(), MAX_COLUMNS, MAX_ROWS, 0);

        // Names and heads, laid out again only when the list or the screen width changed.
        let Ok(mut names) = self.names.lock() else { return Flow::Continue };
        if names.as_ref().is_none_or(|n| !same_source(n, &list.entries, w)) {
            let ping_w = draw.text_width("9999ms");
            let mut cell_w: f32 = 60.0;
            for e in &list.entries[view.first..view.end] {
                let name = host.text_string(&e.display).unwrap_or_else(|_| e.name.clone());
                cell_w = cell_w.max(HEAD_W + draw.text_width(&name) + ping_w + 8.0);
            }
            let cols = view.columns.max(1) as f32;
            let total_w = cols * cell_w + (cols - 1.0) * PAD;
            let left = (w - total_w) / 2.0;
            let mut draws = Vec::with_capacity(view.end - view.first);
            for index in view.first..view.end {
                let Some((row, col)) = view.cell(index) else { continue };
                let e = &list.entries[index];
                let x = left + col as f32 * (cell_w + PAD);
                let y = TOP + row as f32 * (ROW_H + 1.0);
                let colour = if e.game_mode == GameMode::Spectator { 0xFF90_9090 } else { 0xFFFF_FFFF };
                let text = Text::literal("").append(head(e.uuid)).append(Text::literal(" ")).append(e.display.clone());
                draws.push(GuiDraw::Text { text, x: (x + 1.0) as i32, y: (y + 1.0) as i32, color: colour, shadow: true });
            }
            let source = list.entries.iter().map(|e| (e.uuid, e.display.clone(), e.game_mode)).collect();
            *names = Some(Names { source, width: w, cell_w, draws });
        }
        let Some(names) = names.as_ref() else { return Flow::Continue };
        let cell_w = names.cell_w;
        let cols = view.columns.max(1) as f32;
        let rows = view.rows.max(1) as f32;
        let total_w = cols * cell_w + (cols - 1.0) * PAD;
        let left = (w - total_w) / 2.0;
        let top = TOP;
        let footer_h = ROW_H + PAD;
        // Footer: TPS and own ping; the background is as wide as it or the columns.
        let pieces = footer(tps, 20.0, own_ping);
        let fw: f32 = pieces.iter().map(|(t, _)| draw.text_width(t)).sum();
        let box_w = total_w.max(fw);
        draw.fill(
            [(w - box_w) / 2.0 - PAD, top - PAD, box_w + 2.0 * PAD, rows * (ROW_H + 1.0) + footer_h + 2.0 * PAD],
            0x8000_0000,
        );

        let mut ping = [0u8; 16];
        for index in view.first..view.end {
            let Some((row, col)) = view.cell(index) else { continue };
            let e = &list.entries[index];
            let x = left + col as f32 * (cell_w + PAD);
            let y = top + row as f32 * (ROW_H + 1.0);
            draw.fill([x, y, cell_w, ROW_H], 0x2000_0000);
            let label = ping_label(e.latency, &mut ping);
            let pw = draw.text_width(label);
            draw.text(label, [x + cell_w - pw - 1.0, y + 1.0], opaque(ping_color(e.latency)), true);
        }
        let _ = draw.gui_paint(&names.draws);

        // Footer, centred.
        let mut x = (w - fw) / 2.0;
        let y = top + rows * (ROW_H + 1.0) + PAD;
        for (text, rgb) in &pieces {
            draw.text(text, [x, y], opaque(*rgb), true);
            x += draw.text_width(text);
        }
        event.cancelled = true;
        Flow::Cancel
    }
}
