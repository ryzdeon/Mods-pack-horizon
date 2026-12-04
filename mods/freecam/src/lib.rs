//! Freecam: fly the camera away from the player (Freecam-like).
//!
//! The toggle key (F4 by default, in Controls) detaches the camera at the player's eyes. Then
//! the movement keys fly the camera through blocks, the mouse turns it, and the player stays
//! where it was: its movement keys are emptied and its look is put back each tick. The view
//! switches to third person so the player's body shows where it stands, and back when the
//! camera returns. Attacking and using items are blocked while flying, unless the settings
//! allow them.
//!
//! What the server sees: a player standing still. Chunks still load around the player, not
//! the camera, so flying far shows the edge of the loaded world.
//!
//! Settings: `config/freecam-client.toml` (speed, sprint factor, follow the pitch, allow
//! interactions), reloaded when saved. Client-side only.

use std::sync::Mutex;

use hp_freecam::{lerp, look, step, Flight, Intent};
use mod_api::{
    self, CameraPoseEvent, CameraType, ClientHost, ClientLevelUnloadEvent, ClientTickPostEvent, Config, ConfigKind,
    ConfigLoadingEvent, ConfigReloadingEvent, Flow, HostSide, Hooks, InteractionKeyMappingTriggeredEvent,
    KeyConflictContext, KeyRegistration, MovementInputEvent, RegisterConfigsEvent, Registrar, RegistrationContext,
};

const MOD_ID: &str = "freecam";
const TOGGLE: &str = "toggle";
/// Eye height when the game gives none (a standing player).
const EYE_HEIGHT: f64 = 1.62;

const DEFAULT_CONFIG: &str = "\
# Freecam (freecam). Saved changes apply in game within a second.
# The toggle key is in Options > Controls (F4 by default).

# Flying speed, in blocks per tick (20 ticks a second).
speed = 1.0

# Speed multiplier while sprinting.
sprint_factor = 2.0

# true: forward follows where the camera looks up or down. false: forward stays level,
# jump and sneak change the height.
follow_pitch = false

# Let the player attack and use items while the camera flies: true or false.
allow_interaction = false
";

#[derive(Clone, Copy, PartialEq)]
struct Settings {
    flight: Flight,
    allow_interaction: bool,
}

fn parse_settings(text: &str) -> Settings {
    let mut s = Settings { flight: Flight::default(), allow_interaction: false };
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim().trim_matches('"').trim();
        let number = value.parse::<f64>().ok().filter(|n| n.is_finite());
        match key.trim() {
            "speed" => s.flight.speed = number.map_or(s.flight.speed, |n| n.clamp(0.05, 10.0)),
            "sprint_factor" => s.flight.sprint_factor = number.map_or(s.flight.sprint_factor, |n| n.clamp(1.0, 10.0)),
            "follow_pitch" => s.flight.follow_pitch = value == "true",
            "allow_interaction" => s.allow_interaction = value == "true",
            _ => {}
        }
    }
    s
}

/// The flying camera.
struct Camera {
    /// Position at the last tick and now.
    prev: [f64; 3],
    pos: [f64; 3],
    /// The camera's own yaw and pitch.
    angles: [f32; 2],
    /// The player's look when the camera left; the player is held there.
    frozen: [f32; 2],
    /// This tick's movement keys.
    intent: Intent,
    /// The view to go back to.
    previous_view: CameraType,
}

struct Mod {
    settings: Mutex<Settings>,
    camera: Mutex<Option<Camera>>,
}

impl Default for Mod {
    fn default() -> Self {
        Mod {
            settings: Mutex::new(Settings { flight: Flight::default(), allow_interaction: false }),
            camera: Mutex::new(None),
        }
    }
}

/// The local player's current look.
fn player_look(host: &dyn ClientHost) -> Option<[f32; 2]> {
    host.local_player()?.entity().rotation(host)
}

impl Mod {
    fn start(&self, host: &mut dyn ClientHost) {
        let Some(player) = host.local_player() else { return };
        let entity = player.entity();
        let (Some(pos), Some(rot)) = (entity.position(&*host), entity.rotation(&*host)) else { return };
        let eye = entity.eye_height(&*host).unwrap_or(EYE_HEIGHT);
        let at = [pos[0], pos[1] + eye, pos[2]];
        let previous_view = host.camera_type();
        host.set_camera_type(CameraType::ThirdPersonBack);
        if let Ok(mut cam) = self.camera.lock() {
            *cam = Some(Camera { prev: at, pos: at, angles: rot, frozen: rot, intent: Intent::default(), previous_view });
        }
    }

    fn stop(&self, host: &dyn ClientHost) {
        let Ok(mut cam) = self.camera.lock() else { return };
        if let Some(c) = cam.take() {
            host.set_camera_type(c.previous_view);
        }
    }
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        r.register_key_mapping(
            KeyRegistration::new(TOGGLE, "key.keyboard.f4")
                .label("key.freecam.toggle")
                .category("key.categories.freecam")
                .context(KeyConflictContext::InGame),
        );
    }

    fn register_configs(&self, _host: HostSide, event: &mut RegisterConfigsEvent<'_>) {
        event.configs.push(Config::new(MOD_ID, ConfigKind::Client, DEFAULT_CONFIG));
    }

    fn config_loading(&self, _host: HostSide, event: &mut ConfigLoadingEvent<'_>) {
        if event.config.mod_id == MOD_ID {
            if let Ok(mut s) = self.settings.lock() {
                *s = parse_settings(&event.config.text);
            }
        }
    }

    fn config_reloading(&self, _host: HostSide, event: &mut ConfigReloadingEvent<'_>) {
        if event.config.mod_id == MOD_ID {
            if let Ok(mut s) = self.settings.lock() {
                *s = parse_settings(&event.config.text);
            }
        }
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        while host.consume_click(MOD_ID, TOGGLE) {
            let active = self.camera.lock().is_ok_and(|c| c.is_some());
            if active {
                self.stop(&*host);
            } else {
                self.start(host);
            }
        }
        let flight = self.settings.lock().map(|s| s.flight).unwrap_or_default();
        let Some(rot) = player_look(&*host) else {
            // No player (dead, between worlds): the camera comes back.
            self.stop(&*host);
            return;
        };
        let frozen = {
            let Ok(mut cam) = self.camera.lock() else { return };
            let Some(c) = cam.as_mut() else { return };
            // Keep how far the mouse turned the player, then hold the player still.
            c.angles = look(c.angles, rot, c.frozen);
            c.prev = c.pos;
            c.pos = step(c.pos, c.angles[0], c.angles[1], c.intent, flight);
            c.intent = Intent::default();
            c.frozen
        };
        let _ = host.set_local_rotation(frozen[0], frozen[1]);
    }

    fn movement_input(&self, _host: &dyn ClientHost, event: &mut MovementInputEvent) {
        let Ok(mut cam) = self.camera.lock() else { return };
        let Some(c) = cam.as_mut() else { return };
        // The keys fly the camera; the player gets none.
        c.intent = Intent {
            forward: event.forward,
            strafe: event.strafe,
            jump: event.jump,
            sneak: event.sneak,
            sprint: event.sprint,
        };
        event.forward = 0.0;
        event.strafe = 0.0;
        event.jump = false;
        event.sneak = false;
        event.sprint = false;
        event.forward_key = false;
        event.backward_key = false;
        event.left_key = false;
        event.right_key = false;
    }

    fn camera_pose(&self, host: &dyn ClientHost, event: &mut CameraPoseEvent<'_>) {
        let Ok(cam) = self.camera.lock() else { return };
        let Some(c) = cam.as_ref() else { return };
        // First person would draw the hand over the flying view.
        if host.camera_type() == CameraType::FirstPerson {
            host.set_camera_type(CameraType::ThirdPersonBack);
        }
        *event.position = lerp(c.prev, c.pos, event.partial);
        let [yaw, pitch] = player_look(host).map_or(c.angles, |rot| look(c.angles, rot, c.frozen));
        event.yaw = yaw;
        event.pitch = pitch;
    }

    fn interaction_key_mapping_triggered(
        &self,
        _host: &mut dyn ClientHost,
        event: &mut InteractionKeyMappingTriggeredEvent,
    ) -> Flow {
        let flying = self.camera.lock().is_ok_and(|c| c.is_some());
        let allowed = self.settings.lock().is_ok_and(|s| s.allow_interaction);
        if flying && !allowed {
            event.cancelled = true;
            event.swing_hand = false;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn client_level_unload(&self, host: &mut dyn ClientHost, _event: &mut ClientLevelUnloadEvent<'_>) {
        self.stop(&*host);
    }
}
