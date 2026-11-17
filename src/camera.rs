//! Orbit camera around the unit globe: drag to rotate (with inertia), wheel to zoom (smoothed).

use crate::geo::LatLon;
use glam::{Mat4, Vec3};

const MIN_ALTITUDE: f32 = 0.02; // in Earth radii (~130 km)
const MAX_ALTITUDE: f32 = 8.0;
const MAX_LAT: f32 = 89.0;
/// Inertia decay rate (1/s): velocity is multiplied by exp(-DAMPING * dt).
const DAMPING: f32 = 4.0;
/// Zoom smoothing rate (1/s).
const ZOOM_RATE: f32 = 12.0;

pub struct OrbitCamera {
    /// Point on the globe directly under the camera.
    pub center: LatLon,
    /// Distance from the surface, in Earth radii.
    pub altitude: f32,
    target_altitude: f32,
    /// Angular velocity in degrees/second (lat, lon), used for inertia.
    velocity: (f32, f32),
    dragging: bool,
    /// Vertical field of view, radians.
    pub fov_y: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            center: LatLon::new(30.0, 20.0),
            altitude: 2.0,
            target_altitude: 2.0,
            velocity: (0.0, 0.0),
            dragging: false,
            fov_y: 45f32.to_radians(),
        }
    }
}

impl OrbitCamera {
    /// Degrees of surface arc per screen pixel at the view center (approximate).
    fn degrees_per_pixel(&self, viewport_height: f32) -> f32 {
        let visible = 2.0 * self.altitude * (self.fov_y / 2.0).tan();
        // Never more than ~ the visible hemisphere.
        (visible.min(2.0) / viewport_height.max(1.0)).to_degrees()
    }

    pub fn begin_drag(&mut self) {
        self.dragging = true;
        self.velocity = (0.0, 0.0);
    }

    /// `idle_secs`: time since the last mouse move. A resting mouse means no fling.
    pub fn end_drag(&mut self, idle_secs: f32) {
        self.dragging = false;
        if idle_secs > 0.06 {
            self.velocity = (0.0, 0.0);
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Mouse moved by (dx, dy) pixels while dragging; `dt` is time since last move.
    pub fn drag(&mut self, dx: f32, dy: f32, viewport_height: f32, dt: f32) {
        let k = self.degrees_per_pixel(viewport_height);
        // Longitude degrees shrink with latitude; compensate so drag feels uniform.
        let lon_scale = 1.0 / self.center.lat.to_radians().cos().max(0.2);
        let dlat = dy * k;
        let dlon = -dx * k * lon_scale;
        self.apply(dlat, dlon);
        if dt > 0.0 {
            // Low-pass the velocity so a single jittery event doesn't dominate.
            let v = (dlat / dt, dlon / dt);
            self.velocity = (
                self.velocity.0 * 0.5 + v.0 * 0.5,
                self.velocity.1 * 0.5 + v.1 * 0.5,
            );
        }
    }

    /// Mouse wheel: positive = zoom in.
    pub fn zoom(&mut self, steps: f32) {
        self.target_altitude =
            (self.target_altitude * 0.85f32.powf(steps)).clamp(MIN_ALTITUDE, MAX_ALTITUDE);
    }

    fn apply(&mut self, dlat: f32, dlon: f32) {
        self.center.lat = (self.center.lat + dlat).clamp(-MAX_LAT, MAX_LAT);
        self.center.lon = (self.center.lon + dlon + 540.0).rem_euclid(360.0) - 180.0;
    }

    /// Advance inertia and zoom smoothing. Returns true if the camera is still moving.
    pub fn update(&mut self, dt: f32) -> bool {
        let mut moving = false;
        if !self.dragging {
            let (vlat, vlon) = self.velocity;
            if vlat.abs() + vlon.abs() > 0.01 {
                self.apply(vlat * dt, vlon * dt);
                let decay = (-DAMPING * dt).exp();
                self.velocity = (vlat * decay, vlon * decay);
                moving = true;
            } else {
                self.velocity = (0.0, 0.0);
            }
        }
        let ratio = self.target_altitude / self.altitude;
        if (ratio - 1.0).abs() > 1e-4 {
            // Interpolate in log space so zoom speed feels constant.
            let a = 1.0 - (-ZOOM_RATE * dt).exp();
            self.altitude *= ratio.powf(a);
            moving = true;
        } else {
            self.altitude = self.target_altitude;
        }
        moving
    }

    /// Web-map-like zoom level (0 = whole globe), for display and future globe→map blending.
    pub fn zoom_level(&self) -> f32 {
        (2.0 / self.altitude).log2() + 1.0
    }

    pub fn eye(&self) -> Vec3 {
        self.center.to_xyz() * (1.0 + self.altitude)
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let eye = self.eye();
        let view = glam::camera::rh::view::look_at_mat4(eye, Vec3::ZERO, Vec3::Y);
        let near = (self.altitude * 0.5).max(0.001);
        let far = 1.0 + self.altitude + 1.5;
        let proj = glam::camera::rh::proj::directx::perspective(self.fov_y, aspect, near, far);
        proj * view
    }
}
