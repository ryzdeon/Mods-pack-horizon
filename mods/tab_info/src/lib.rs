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
//! Limits: names are drawn as plain text (no team colours) and without player heads, because
//! the plain drawing call takes text without styles.
//! Client-side only.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use hp_tab_info::{footer, ping_color, TabView, TpsEstimator};
use mod_api::{
    self, ClientHost, ClientPacketEvent, ClientTickPostEvent, Flow, GameMode, GuiLayerPreEvent, Hooks,
    KeyMappingPreEvent,
};

const TAB_LAYER: &str = "minecraft:tab_list";
const PLAYER_LIST_KEY: &str = "key.playerlist";
const MAX_COLUMNS: usize = 4;
const MAX_ROWS: usize = 20;
const ROW_H: f32 = 9.0;
const PAD: f32 = 2.0;

struct State {
    tps: TpsEstimator,
    time_packet_pending: bool,
}

struct Mod {
    started: Instant,
    state: Mutex<State>,
    /// The player-list key is held.
    list_key_held: AtomicBool,
}

impl Default for Mod {
    fn default() -> Self {
        Mod {
            started: Instant::now(),
            state: Mutex::new(State { tps: TpsEstimator::default(), time_packet_pending: false }),
            list_key_held: AtomicBool::new(false),
        }
    }
}

impl Mod {
    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }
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

        // Column width: the widest "name  123ms".
        let mut cell_w: f32 = 60.0;
        for e in &list.entries[view.first..view.end] {
            let name_w = draw.text_width(&e.name);
            let ping_w = draw.text_width(&format!("{}ms", e.latency.max(0)));
            cell_w = cell_w.max(name_w + ping_w + 12.0);
        }
        let cols = view.columns.max(1) as f32;
        let rows = view.rows.max(1) as f32;
        let total_w = cols * cell_w + (cols - 1.0) * PAD;
        let left = (w - total_w) / 2.0;
        let top = 10.0;
        let footer_h = ROW_H + PAD;
        // Footer: TPS and own ping; the background is as wide as it or the columns.
        let pieces = footer(tps, 20.0, own_ping);
        let fw: f32 = pieces.iter().map(|(t, _)| draw.text_width(t)).sum();
        let box_w = total_w.max(fw);
        draw.fill(
            [(w - box_w) / 2.0 - PAD, top - PAD, box_w + 2.0 * PAD, rows * (ROW_H + 1.0) + footer_h + 2.0 * PAD],
            0x8000_0000,
        );

        for index in view.first..view.end {
            let Some((row, col)) = view.cell(index) else { continue };
            let e = &list.entries[index];
            let x = left + col as f32 * (cell_w + PAD);
            let y = top + row as f32 * (ROW_H + 1.0);
            draw.fill([x, y, cell_w, ROW_H], 0x2000_0000);
            let name_colour = if e.game_mode == GameMode::Spectator { 0xFF90_9090 } else { 0xFFFF_FFFF };
            draw.text(&e.name, [x + 1.0, y + 1.0], name_colour, true);
            let ping = if e.latency < 0 { "?".to_owned() } else { format!("{}ms", e.latency) };
            let pw = draw.text_width(&ping);
            draw.text(&ping, [x + cell_w - pw - 1.0, y + 1.0], opaque(ping_color(e.latency)), true);
        }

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
