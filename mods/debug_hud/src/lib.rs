//! Debug HUD: readable, coloured lines on the F3 screen (BetterF3-like).
//!
//! Horizon lets a mod add entries to the F3 screen, not replace it. This mod adds two
//! entries, each switched on or off in vanilla's debug options like vanilla's own entries:
//! * `debug_hud:coordinates` (position group): FPS (coloured), XYZ, block, chunk, facing;
//! * `debug_hud:world` (position group): dimension, biome, in-game time and day.
//! Turn vanilla's verbose entries off in the debug options for a short, readable screen.
//!
//! Client-side only.

use hp_debug_format::{day_and_clock, pretty_id, Direction};
use mod_api::{
    self, ClientHost, DebugEntry, DebugEntryLinesEvent, DebugGroup, Hooks, RegisterDebugEntriesEvent,
    RegistrationContext,
};

const COORDINATES: &str = "debug_hud:coordinates";
const WORLD: &str = "debug_hud:world";

// Legacy colour codes: labels in one colour, values in white.
const LABEL_POS: &str = "§b";
const LABEL_WORLD: &str = "§a";
const VALUE: &str = "§f";

#[derive(Default)]
struct Mod;

fn line(label_colour: &str, label: &str, value: &str) -> String {
    format!("{label_colour}{label}: {VALUE}{value}")
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register_debug_entries(&self, _context: &RegistrationContext, event: &mut RegisterDebugEntriesEvent<'_>) {
        event.entries.push(DebugEntry { id: COORDINATES.to_owned(), group: DebugGroup::Position });
        event.entries.push(DebugEntry { id: WORLD.to_owned(), group: DebugGroup::Position });
    }

    fn debug_entry_lines(&self, host: &dyn ClientHost, event: &mut DebugEntryLinesEvent<'_>) {
        if event.id != COORDINATES && event.id != WORLD {
            return;
        }
        let Some(player) = host.local_player() else { return };
        let entity = player.entity();
        let Some([x, y, z]) = entity.position(host) else { return };
        let block = [x.floor() as i64, y.floor() as i64, z.floor() as i64];

        if event.id == COORDINATES {
            if let Some(stats) = host.client_session().client_frame_stats() {
                let fps = stats.fps.round() as u32;
                let colour = if fps >= 60 { "§a" } else if fps >= 30 { "§e" } else { "§c" };
                event.lines.push(format!("{LABEL_POS}FPS: {colour}{fps}"));
            }
            event.lines.push(line(LABEL_POS, "XYZ", &format!("{x:.3} / {y:.3} / {z:.3}")));
            event.lines.push(line(LABEL_POS, "Block", &format!("{} {} {}", block[0], block[1], block[2])));
            event.lines.push(line(
                LABEL_POS,
                "Chunk",
                &format!(
                    "{} {} {} in {} {} {}",
                    block[0].rem_euclid(16),
                    block[1].rem_euclid(16),
                    block[2].rem_euclid(16),
                    block[0].div_euclid(16),
                    block[1].div_euclid(16),
                    block[2].div_euclid(16)
                ),
            ));
            if let Some([yaw, pitch]) = entity.rotation(host) {
                let d = Direction::from_yaw(yaw);
                let wrapped = (yaw + 180.0).rem_euclid(360.0) - 180.0;
                event.lines.push(line(
                    LABEL_POS,
                    "Facing",
                    &format!("{} ({}) ({wrapped:.1} / {pitch:.1})", d.name(), d.axis_hint()),
                ));
            }
            return;
        }

        // WORLD
        if let Some(dim) = player.dimension(host) {
            event.lines.push(line(LABEL_WORLD, "Dimension", &pretty_id(&dim.to_string())));
        }
        if let Some(level) = entity.level(host) {
            let pos = [block[0] as i32, block[1] as i32, block[2] as i32];
            if let Some(biome) = level.client_biome(host, pos) {
                event.lines.push(line(LABEL_WORLD, "Biome", &pretty_id(&biome)));
            }
            if let Some(t) = level.day_time(host) {
                let (day, clock) = day_and_clock(t);
                event.lines.push(line(LABEL_WORLD, "Time", &format!("{clock} (day {day})")));
            }
        }
    }
}
