//! Camera for the globe/map. The camera always hangs straight above `center` and looks down
//! (in the local frame of `projection.rs`); rotating the globe and panning the map are both
//! just changes of `center`. Wheel zoom is smoothed and anchored at the cursor.

use crate::geo::{LatLon, MERCATOR_MAX_LAT};
use crate::projection::{morph_t, wrap_lon};
use glam::{Mat4, Vec3};

const MIN_ALTITUDE: f32 = 0.001; // in Earth radii (~6 km)
const MAX_ALTITUDE: f32 = 8.0;
/// Inertia decay rate (1/s): velocity is multiplied by exp(-DAMPING * dt).
const DAMPING: f32 = 4.0;
/// Zoom smoothing rate (1/s).
const ZOOM_RATE: f32 = 12.0;

pub struct OrbitCamera {
    /// Point on the Earth directly under the camera.
    pub center: LatLon,
    /// Distance from the surface, in Earth radii.
    pub altitude: f32,
    target_altitude: f32,
    /// Angular velocity in degrees/second (lat, lon), used for inertia.
    velocity: (f32, f32),
    dragging: bool,
    /// Cursor offset from the viewport center (pixels, y down) to zoom towards.
    zoom_anchor: Option<(f32, f32)>,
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
            zoom_anchor: None,
            fov_y: 45f32.to_radians(),
        }
    }
}

impl OrbitCamera {
    /// Camera above `center` at `altitude_km` (clamped to the allowed range).
    pub fn looking_at(center: LatLon, altitude_km: f32) -> Self {
        let altitude = (altitude_km / crate::geo::EARTH_RADIUS_KM).clamp(MIN_ALTITUDE, MAX_ALTITUDE);
        Self {
            center,
            altitude,
            target_altitude: altitude,
            ..Default::default()
        }
    }

    /// Local-frame units (≈ radians of arc at the center) per screen pixel.
    fn units_per_pixel(&self, viewport_height: f32) -> f32 {
        2.0 * self.altitude * (self.fov_y / 2.0).tan() / viewport_height.max(1.0)
    }

    /// Move the center by a local-frame offset (x east, y north), in radians at the center.
    fn shift(&mut self, dx: f32, dy: f32) {
        // On the map, 1 local unit north = 1/cos(lat_c) Mercator units = ~1 radian of latitude
        // at the center; east needs the 1/cos(lat) stretch. The same holds on the globe.
        let lon_scale = 1.0 / self.center.lat.to_radians().cos().max(0.05);
        self.apply(dy.to_degrees(), dx.to_degrees() * lon_scale);
    }

    fn apply(&mut self, dlat: f32, dlon: f32) {
        self.center.lat = (self.center.lat + dlat).clamp(-MERCATOR_MAX_LAT, MERCATOR_MAX_LAT);
        self.center.lon = wrap_lon(self.center.lon + dlon);
    }

    /// Jump the center (e.g. to follow a ship); cancels inertia.
    pub fn set_center(&mut self, c: LatLon) {
        self.center = LatLon::new(c.lat.clamp(-MERCATOR_MAX_LAT, MERCATOR_MAX_LAT), c.lon);
        self.velocity = (0.0, 0.0);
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
    /// The grabbed point follows the cursor (exactly on the map, near the center on the globe).
    pub fn drag(&mut self, dx: f32, dy: f32, viewport_height: f32, dt: f32) {
        // On the globe, never rotate faster than "the whole visible disc per screen".
        let k = self.units_per_pixel(viewport_height).min(2.0 / viewport_height.max(1.0));
        let before = self.center;
        self.shift(-dx * k, dy * k);
        if dt > 0.0 {
            let dlat = self.center.lat - before.lat;
            let dlon = wrap_lon(self.center.lon - before.lon);
            // Low-pass the velocity so a single jittery event doesn't dominate.
            self.velocity = (
                self.velocity.0 * 0.5 + dlat / dt * 0.5,
                self.velocity.1 * 0.5 + dlon / dt * 0.5,
            );
        }
    }

    /// Mouse wheel: positive = zoom in. `anchor`: cursor offset from the viewport center
    /// in pixels (y down); the point under it stays put while zooming.
    pub fn zoom(&mut self, steps: f32, anchor: Option<(f32, f32)>) {
        self.target_altitude =
            (self.target_altitude * 0.85f32.powf(steps)).clamp(MIN_ALTITUDE, MAX_ALTITUDE);
        self.zoom_anchor = anchor;
    }

    /// Advance inertia and zoom smoothing. Returns true if the camera is still moving.
    pub fn update(&mut self, dt: f32, viewport_height: f32) -> bool {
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
            let old = self.altitude;
            self.altitude *= ratio.powf(a);
            self.keep_anchor(old, viewport_height);
            moving = true;
        } else {
            let old = self.altitude;
            self.altitude = self.target_altitude;
            self.keep_anchor(old, viewport_height);
            self.zoom_anchor = None;
        }
        moving
    }

    /// After an altitude change old → current, shift the center so the point under the
    /// zoom anchor stays under it. Exact on the flat map; on the globe it is faded out,
    /// since there the cursor may be off the Earth.
    fn keep_anchor(&mut self, old_altitude: f32, viewport_height: f32) {
        let Some((ax, ay)) = self.zoom_anchor else { return };
        let weight = ((self.zoom_level() - 2.0) / 2.0).clamp(0.0, 1.0);
        let k_old = 2.0 * old_altitude * (self.fov_y / 2.0).tan() / viewport_height.max(1.0);
        let k_new = self.units_per_pixel(viewport_height);
        let d = (k_old - k_new) * weight;
        self.shift(ax * d, -ay * d);
    }

    /// Degrees of arc per screen pixel at the view center.
    pub fn degrees_per_pixel(&self, viewport_height: f32) -> f32 {
        self.units_per_pixel(viewport_height).to_degrees()
    }

    /// Angular radius (radians) of a cap around the center that covers the visible surface.
    pub fn view_radius(&self, aspect: f32) -> f32 {
        let flat = self.altitude * (self.fov_y / 2.0).tan() * aspect.max(1.0) * 1.5;
        // On the globe nothing beyond the horizon is visible.
        let horizon = (1.0 / (1.0 + self.altitude)).acos();
        flat.min(horizon).max(1e-4)
    }

    /// Web-map-like zoom level (≈1 = whole globe).
    pub fn zoom_level(&self) -> f32 {
        (2.0 / self.altitude).log2() + 1.0
    }

    /// Globe → map blend factor for the current zoom.
    pub fn morph(&self) -> f32 {
        morph_t(self.zoom_level())
    }

    /// View-projection matrix in the local frame (camera above the origin, looking down -Z).
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let eye = Vec3::new(0.0, 0.0, self.altitude);
        let view = glam::camera::rh::view::look_at_mat4(eye, Vec3::ZERO, Vec3::Y);
        let near = (self.altitude * 0.5).max(1e-5);
        let far = self.altitude + 2.5; // the far side of the globe is at z = -2
        let proj = glam::camera::rh::proj::directx::perspective(self.fov_y, aspect, near, far);
        proj * view
    }
}
