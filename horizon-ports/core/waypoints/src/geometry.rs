//! Minimap geometry.
//!
//! Map space: origin at the minimap centre, `+x` to the right, `+y` down, in pixels.
//! World space: Minecraft axes (`+x` east, `+z` south). Yaw follows Minecraft: 0° faces
//! south (+z), 90° faces west (−x), 180° north, 270° east.

/// Shape of the minimap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shape {
    /// Round.
    #[default]
    Circle,
    /// Square.
    Square,
}

/// Converts a world offset (target − player, in blocks) to map pixels.
///
/// With `rotate`, the map turns with the player so that "forward" is always up; otherwise
/// north is up. `scale` is pixels per block.
pub fn world_to_map(dx: f64, dz: f64, player_yaw_deg: f32, rotate: bool, scale: f64) -> (f64, f64) {
    if !rotate {
        return (dx * scale, dz * scale);
    }
    // Facing direction in world space: (-sin(yaw), cos(yaw)).
    let yaw = f64::from(player_yaw_deg).to_radians();
    let (sin, cos) = yaw.sin_cos();
    let forward = -dx * sin + dz * cos; // distance ahead
    let right = -dx * cos - dz * sin; // distance to the right
    (right * scale, -forward * scale)
}

/// Keeps a point inside the minimap. Returns the point and whether it had to be moved
/// (draw such waypoints as edge markers).
pub fn clamp_to_shape(x: f64, y: f64, radius: f64, shape: Shape) -> (f64, f64, bool) {
    match shape {
        Shape::Circle => {
            let d = (x * x + y * y).sqrt();
            if d <= radius || d == 0.0 {
                (x, y, false)
            } else {
                (x / d * radius, y / d * radius, true)
            }
        }
        Shape::Square => {
            let m = x.abs().max(y.abs());
            if m <= radius {
                (x, y, false)
            } else {
                (x / m * radius, y / m * radius, true)
            }
        }
    }
}

/// True if a map point is inside the minimap shape.
pub fn inside(x: f64, y: f64, radius: f64, shape: Shape) -> bool {
    !clamp_to_shape(x, y, radius, shape).2
}

/// Zoom levels for the minimap, in pixels per block, from far to near.
pub const ZOOM_LEVELS: [f64; 6] = [0.5, 1.0, 2.0, 3.0, 4.0, 6.0];

/// Next zoom level (`step` = +1 to zoom in, −1 to zoom out), clamped to [`ZOOM_LEVELS`].
pub fn step_zoom(index: usize, step: i32) -> usize {
    let last = ZOOM_LEVELS.len() - 1;
    let i = index.min(last) as i64 + i64::from(step);
    i.clamp(0, last as i64) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    #[test]
    fn north_up_map() {
        // A target 10 blocks north (−z) is drawn above the centre.
        assert!(near(world_to_map(0.0, -10.0, 0.0, false, 1.0), (0.0, -10.0)));
        assert!(near(world_to_map(5.0, 0.0, 123.0, false, 2.0), (10.0, 0.0)));
    }

    #[test]
    fn rotating_map_puts_forward_up() {
        // Facing south (yaw 0): a target to the south is straight up.
        assert!(near(world_to_map(0.0, 10.0, 0.0, true, 1.0), (0.0, -10.0)));
        // Facing south, east (+x) is on the player's left.
        assert!(near(world_to_map(10.0, 0.0, 0.0, true, 1.0), (-10.0, 0.0)));
        // Facing north (yaw 180): a target to the north is straight up.
        assert!(near(world_to_map(0.0, -10.0, 180.0, true, 1.0), (0.0, -10.0)));
        // Facing east (yaw 270): a target to the east is straight up.
        assert!(near(world_to_map(10.0, 0.0, 270.0, true, 1.0), (0.0, -10.0)));
    }

    #[test]
    fn clamping() {
        assert_eq!(clamp_to_shape(3.0, 4.0, 10.0, Shape::Circle), (3.0, 4.0, false));
        let (x, y, moved) = clamp_to_shape(30.0, 40.0, 10.0, Shape::Circle);
        assert!(moved && near((x, y), (6.0, 8.0)));
        let (x, y, moved) = clamp_to_shape(20.0, 5.0, 10.0, Shape::Square);
        assert!(moved && near((x, y), (10.0, 2.5)));
        assert!(inside(9.0, 9.0, 10.0, Shape::Square));
        assert!(!inside(9.0, 9.0, 10.0, Shape::Circle));
    }

    #[test]
    fn zoom_steps() {
        assert_eq!(step_zoom(0, -1), 0);
        assert_eq!(step_zoom(1, 1), 2);
        assert_eq!(step_zoom(5, 3), 5);
    }
}
