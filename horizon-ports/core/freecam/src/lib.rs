//! A free camera's movement, independent of the game.
//!
//! The camera flies through blocks from the movement keys: forward and back along where it
//! looks (level, or following the pitch when `follow_pitch`), left and right, up with jump,
//! down with sneak, faster with sprint. Positions move once per tick; [`lerp`] smooths them
//! between ticks for each frame.
//!
//! Freecam (MIT) is the model; this is an independent implementation.

/// The movement keys of one tick, as the game reads them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Intent {
    /// Forward (+1) or back (-1).
    pub forward: f32,
    /// Left (+1) or right (-1), Minecraft's sign.
    pub strafe: f32,
    /// Up.
    pub jump: bool,
    /// Down.
    pub sneak: bool,
    /// Faster.
    pub sprint: bool,
}

/// How the camera flies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flight {
    /// Blocks per tick.
    pub speed: f64,
    /// Speed multiplier while sprinting.
    pub sprint_factor: f64,
    /// Forward follows the pitch (else it stays level and only jump/sneak change height).
    pub follow_pitch: bool,
}

impl Default for Flight {
    fn default() -> Self {
        Flight { speed: 1.0, sprint_factor: 2.0, follow_pitch: false }
    }
}

/// Position after one tick of `intent`, looking at `yaw`/`pitch` (degrees, Minecraft's axes:
/// yaw 0 looks toward +Z, 90 toward -X; pitch 90 looks down).
pub fn step(pos: [f64; 3], yaw: f32, pitch: f32, intent: Intent, flight: Flight) -> [f64; 3] {
    let yaw = f64::from(yaw).to_radians();
    let pitch = f64::from(pitch).to_radians();
    let (sin_y, cos_y) = yaw.sin_cos();
    // Forward and left in the level plane.
    let mut forward = [-sin_y, 0.0, cos_y];
    let left = [cos_y, 0.0, sin_y];
    if flight.follow_pitch {
        let (sin_p, cos_p) = pitch.sin_cos();
        forward = [-sin_y * cos_p, -sin_p, cos_y * cos_p];
    }
    let f = f64::from(intent.forward.clamp(-1.0, 1.0));
    let s = f64::from(intent.strafe.clamp(-1.0, 1.0));
    let up = f64::from(i8::from(intent.jump) - i8::from(intent.sneak));
    let mut v = [0.0; 3];
    for (i, item) in v.iter_mut().enumerate() {
        *item = forward[i] * f + left[i] * s;
    }
    v[1] += up;
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len < 1e-9 {
        return pos;
    }
    let speed = flight.speed * if intent.sprint { flight.sprint_factor } else { 1.0 };
    let k = speed / len;
    [pos[0] + v[0] * k, pos[1] + v[1] * k, pos[2] + v[2] * k]
}

/// The position `partial` ticks (0–1) from `prev` toward `now`.
pub fn lerp(prev: [f64; 3], now: [f64; 3], partial: f32) -> [f64; 3] {
    let t = f64::from(partial.clamp(0.0, 1.0));
    [prev[0] + (now[0] - prev[0]) * t, prev[1] + (now[1] - prev[1]) * t, prev[2] + (now[2] - prev[2]) * t]
}

/// The camera's look: its own angles turned by how far the mouse turned the player since the
/// player was frozen at `frozen`. Pitch stays within ±90°.
pub fn look(camera: [f32; 2], player: [f32; 2], frozen: [f32; 2]) -> [f32; 2] {
    let yaw = camera[0] + (player[0] - frozen[0]);
    let pitch = (camera[1] + (player[1] - frozen[1])).clamp(-90.0, 90.0);
    [yaw, pitch]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    }

    #[test]
    fn flies_where_it_looks() {
        let flight = Flight::default();
        let fwd = Intent { forward: 1.0, ..Intent::default() };
        // Yaw 0 looks toward +Z.
        assert!(close(step([0.0; 3], 0.0, 0.0, fwd, flight), [0.0, 0.0, 1.0]));
        // Yaw 90 looks toward -X.
        assert!(close(step([0.0; 3], 90.0, 0.0, fwd, flight), [-1.0, 0.0, 0.0]));
        // Level flight ignores the pitch; following it goes down when looking down.
        assert!(close(step([0.0; 3], 0.0, 90.0, fwd, flight), [0.0, 0.0, 1.0]));
        let pitched = Flight { follow_pitch: true, ..flight };
        assert!(close(step([0.0; 3], 0.0, 90.0, fwd, pitched), [0.0, -1.0, 0.0]));
        // Strafe left at yaw 0 goes toward +X; jump goes up; sprint doubles.
        let left = Intent { strafe: 1.0, ..Intent::default() };
        assert!(close(step([0.0; 3], 0.0, 0.0, left, flight), [1.0, 0.0, 0.0]));
        let up = Intent { jump: true, sprint: true, ..Intent::default() };
        assert!(close(step([0.0; 3], 0.0, 0.0, up, flight), [0.0, 2.0, 0.0]));
        // Diagonals are not faster; no key, no move.
        let diag = Intent { forward: 1.0, strafe: 1.0, ..Intent::default() };
        let p = step([0.0; 3], 0.0, 0.0, diag, flight);
        assert!(((p[0] * p[0] + p[2] * p[2]).sqrt() - 1.0).abs() < 1e-9);
        assert!(close(step([5.0, 6.0, 7.0], 0.0, 0.0, Intent::default(), flight), [5.0, 6.0, 7.0]));
    }

    #[test]
    fn smoothing_and_look() {
        assert!(close(lerp([0.0; 3], [2.0, 4.0, 6.0], 0.5), [1.0, 2.0, 3.0]));
        assert!(close(lerp([0.0; 3], [2.0, 4.0, 6.0], 3.0), [2.0, 4.0, 6.0]));
        assert_eq!(look([10.0, 0.0], [35.0, 20.0], [30.0, 10.0]), [15.0, 10.0]);
        assert_eq!(look([0.0, 80.0], [0.0, 50.0], [0.0, 10.0]), [0.0, 90.0]);
    }
}
