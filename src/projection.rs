//! Globe ↔ flat map morph. This must stay in sync with `render/globe.wgsl`.
//!
//! Everything is expressed in a *local frame* around the camera center point C:
//! - x = east, y = north, z = up (out of the surface at C); C itself is at the origin.
//! - Sphere: the unit globe rotated so C is at (0,0,1), then shifted down by 1.
//! - Map: Web Mercator relative to C, scaled by cos(lat_C) so that near C the map and
//!   the sphere agree to first order. That is what makes the transition seamless.
//!
//! The final position is `mix(sphere, map, t)`, where `t = morph_t(zoom)`.

use crate::geo::{mercator_y, LatLon};
use glam::Vec3;

/// Zoom level where the globe starts to flatten.
pub const MORPH_START_ZOOM: f32 = 3.0;
/// Zoom level where the view is a fully flat map.
pub const MORPH_END_ZOOM: f32 = 5.0;

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 0 = globe, 1 = flat map.
pub fn morph_t(zoom: f32) -> f32 {
    smoothstep(MORPH_START_ZOOM, MORPH_END_ZOOM, zoom)
}

/// Wrap a longitude difference in degrees to [-180, 180).
pub fn wrap_lon(d: f32) -> f32 {
    (d + 540.0).rem_euclid(360.0) - 180.0
}

/// Position of a point on the sphere, in the local frame of `center`.
pub fn sphere_local(p: LatLon, center: LatLon) -> Vec3 {
    let (lat, rel) = (p.lat.to_radians(), wrap_lon(p.lon - center.lon).to_radians());
    let latc = center.lat.to_radians();
    // Rotate about Y so the center longitude is at 0...
    let (x, y, z) = (lat.cos() * rel.sin(), lat.sin(), lat.cos() * rel.cos());
    // ...then about X so the center latitude is on the equator.
    let (y2, z2) = (y * latc.cos() - z * latc.sin(), y * latc.sin() + z * latc.cos());
    Vec3::new(x, y2, z2 - 1.0)
}

/// Position of a point on the flat Mercator map, in the local frame of `center`.
pub fn map_local(p: LatLon, center: LatLon) -> Vec3 {
    let k = center.lat.to_radians().cos();
    let x = wrap_lon(p.lon - center.lon).to_radians() * k;
    let y = (mercator_y(p.lat) - mercator_y(center.lat)) * k;
    Vec3::new(x, y, 0.0)
}

/// Morphed position (CPU mirror of the vertex shader; layers like ships will use it).
pub fn project(p: LatLon, center: LatLon, t: f32) -> Vec3 {
    sphere_local(p, center).lerp(map_local(p, center), t)
}

/// 1 when the surface point faces the camera, fading to 0 at the globe's horizon
/// (mirror of `surface_visibility` in projection.wgsl).
pub fn visibility(p: LatLon, center: LatLon, t: f32, altitude: f32) -> f32 {
    let s = sphere_local(p, center);
    let pos = s.lerp(map_local(p, center), t);
    let n = (s + Vec3::Z).lerp(Vec3::Z, t).normalize();
    let v = (Vec3::new(0.0, 0.0, altitude) - pos).normalize();
    let x = (n.dot(v) / 0.03).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_is_origin() {
        let c = LatLon::new(48.0, 11.0);
        for t in [0.0, 0.5, 1.0] {
            assert!(project(c, c, t).length() < 1e-5);
        }
    }

    #[test]
    fn sphere_and_map_agree_near_center() {
        // A point ~0.5° away: both projections must be within a tiny fraction of the offset.
        let c = LatLon::new(55.0, 37.0);
        let p = LatLon::new(55.4, 37.5);
        let s = sphere_local(p, c);
        let m = map_local(p, c);
        let offset = m.length();
        assert!((s - m).length() < offset * 0.02, "s={s:?} m={m:?}");
    }

    #[test]
    fn north_is_up_east_is_right() {
        let c = LatLon::new(10.0, 20.0);
        for t in [0.0, 1.0] {
            let n = project(LatLon::new(11.0, 20.0), c, t);
            let e = project(LatLon::new(10.0, 21.0), c, t);
            assert!(n.y > 0.0 && n.x.abs() < 1e-4);
            assert!(e.x > 0.0);
        }
    }
}
