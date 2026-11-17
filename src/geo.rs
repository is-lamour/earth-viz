//! Geographic math: lat/lon <-> unit-sphere xyz <-> Web Mercator.
//!
//! Conventions (shared with the shaders):
//! - Sphere is the unit sphere, +Y = north pole, lon 0 at +Z, lon +90° (east) at +X.
//! - Mercator plane coordinates are normalized so x ∈ [-π, π] (lon in radians)
//!   and y = ln(tan(π/4 + φ/2)), i.e. the map has the same "radius" as the sphere.

use glam::Vec3;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

/// Mean Earth radius.
pub const EARTH_RADIUS_KM: f32 = 6371.0;

/// Max latitude shown on the Web Mercator map (degrees).
pub const MERCATOR_MAX_LAT: f32 = 85.051_13;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LatLon {
    /// Degrees, north positive.
    pub lat: f32,
    /// Degrees, east positive.
    pub lon: f32,
}

impl LatLon {
    pub const fn new(lat: f32, lon: f32) -> Self {
        Self { lat, lon }
    }

    pub fn to_xyz(self) -> Vec3 {
        let (lat, lon) = (self.lat.to_radians(), self.lon.to_radians());
        Vec3::new(lat.cos() * lon.sin(), lat.sin(), lat.cos() * lon.cos())
    }

    pub fn from_xyz(p: Vec3) -> Self {
        let p = p.normalize_or_zero();
        Self {
            lat: p.y.clamp(-1.0, 1.0).asin().to_degrees(),
            lon: p.x.atan2(p.z).to_degrees(),
        }
    }
}

/// Mean Earth radius in nautical miles.
pub const EARTH_RADIUS_NM: f32 = 3440.065;

impl LatLon {
    /// Central angle to another point, radians (robust for tiny and antipodal distances).
    pub fn angle_to(self, other: LatLon) -> f32 {
        let (a, b) = (self.to_xyz(), other.to_xyz());
        a.cross(b).length().atan2(a.dot(b))
    }

    /// Great-circle distance in nautical miles.
    pub fn distance_nm(self, other: LatLon) -> f32 {
        self.angle_to(other) * EARTH_RADIUS_NM
    }

    /// Point at fraction `f` along the great circle to `other` (spherical interpolation).
    pub fn interpolate(self, other: LatLon, f: f32) -> LatLon {
        let (a, b) = (self.to_xyz(), other.to_xyz());
        let omega = self.angle_to(other);
        if omega < 1e-6 {
            return LatLon::from_xyz(a.lerp(b, f));
        }
        let s = omega.sin();
        let p = a * (((1.0 - f) * omega).sin() / s) + b * ((f * omega).sin() / s);
        LatLon::from_xyz(p)
    }

    /// Initial great-circle bearing towards `other`, degrees clockwise from north in [0, 360).
    pub fn bearing_to(self, other: LatLon) -> f32 {
        let (lat1, lat2) = (self.lat.to_radians(), other.lat.to_radians());
        let dlon = (other.lon - self.lon).to_radians();
        let y = dlon.sin() * lat2.cos();
        let x = lat1.cos() * lat2.sin() - lat1.sin() * lat2.cos() * dlon.cos();
        y.atan2(x).to_degrees().rem_euclid(360.0)
    }
}

/// Web Mercator y for a latitude in degrees (clamped to the map limit).
pub fn mercator_y(lat_deg: f32) -> f32 {
    let phi = lat_deg.clamp(-MERCATOR_MAX_LAT, MERCATOR_MAX_LAT).to_radians();
    (FRAC_PI_4 + phi / 2.0).tan().ln()
}

/// Inverse of [`mercator_y`], returns degrees.
pub fn mercator_lat(y: f32) -> f32 {
    (2.0 * y.exp().atan() - FRAC_PI_2).to_degrees()
}

/// Approximate subsolar point (where the sun is at zenith) for a UNIX time in seconds.
/// Accuracy ~1°, enough for a day/night terminator.
pub fn subsolar_point(unix_secs: f64) -> LatLon {
    let days = unix_secs / 86_400.0;
    let day_of_year = (days % 365.2422) as f32; // close enough to calendar day
    let utc_hours = ((unix_secs % 86_400.0) / 3600.0) as f32;
    let decl = -23.44 * (std::f32::consts::TAU / 365.0 * (day_of_year + 10.0 - 1.0)).cos();
    let lon = (12.0 - utc_hours) * 15.0;
    LatLon::new(decl, (lon + 540.0).rem_euclid(360.0) - 180.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xyz_roundtrip() {
        for &(lat, lon) in &[(0.0, 0.0), (45.0, 90.0), (-30.0, -120.0), (60.0, 179.0)] {
            let ll = LatLon::new(lat, lon);
            let back = LatLon::from_xyz(ll.to_xyz());
            assert!((back.lat - lat).abs() < 1e-3 && (back.lon - lon).abs() < 1e-3);
        }
    }

    #[test]
    fn great_circle_helpers() {
        let a = LatLon::new(0.0, 0.0);
        let b = LatLon::new(0.0, 90.0);
        assert!((a.distance_nm(b) - EARTH_RADIUS_NM * std::f32::consts::FRAC_PI_2).abs() < 0.5);
        let mid = a.interpolate(b, 0.5);
        assert!(mid.lat.abs() < 1e-3 && (mid.lon - 45.0).abs() < 1e-3);
        assert!((a.bearing_to(b) - 90.0).abs() < 1e-3);
        assert!((a.bearing_to(LatLon::new(10.0, 0.0))).abs() < 1e-3);
    }

    #[test]
    fn mercator_roundtrip() {
        for lat in [-80.0, -10.0, 0.0, 33.3, 85.0] {
            assert!((mercator_lat(mercator_y(lat)) - lat).abs() < 1e-3);
        }
    }
}
