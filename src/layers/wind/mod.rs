//! Wind layer: a gridded u/v field (like GFS / Open-Meteo data) and flow particles.
//!
//! `WindSource` hides where the field comes from: `SyntheticWind` generates a plausible
//! global circulation, `GfsWind` loads the latest NOAA GFS analysis.

#[cfg(not(target_arch = "wasm32"))]
pub mod gfs_source;
pub mod particles;
pub mod synthetic;

use crate::geo::LatLon;

/// Regular lat/lon grid of wind vectors at ~10 m, m/s.
/// Row 0 = lat +90, last row = lat -90; column 0 = lon -180, spacing 360/width.
pub struct WindField {
    pub width: usize,
    pub height: usize,
    /// Eastward component, m/s.
    pub u: Vec<f32>,
    /// Northward component, m/s.
    pub v: Vec<f32>,
    /// UNIX time the field is valid for.
    pub valid_time: f64,
}

impl WindField {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            u: vec![0.0; width * height],
            v: vec![0.0; width * height],
            valid_time: 0.0,
        }
    }

    pub fn lat_of_row(&self, row: usize) -> f32 {
        90.0 - 180.0 * row as f32 / (self.height - 1) as f32
    }

    pub fn lon_of_col(&self, col: usize) -> f32 {
        -180.0 + 360.0 * col as f32 / self.width as f32
    }

    /// Bilinear sample (wraps in longitude). Returns (u, v) in m/s.
    pub fn sample(&self, p: LatLon) -> (f32, f32) {
        let fx = (p.lon + 180.0) / 360.0 * self.width as f32;
        let fy = ((90.0 - p.lat) / 180.0 * (self.height - 1) as f32).clamp(0.0, (self.height - 1) as f32);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let w = self.width as i64;
        let xa = (x0 as i64).rem_euclid(w) as usize;
        let xb = (xa + 1) % self.width;
        let ya = y0 as usize;
        let yb = (ya + 1).min(self.height - 1);
        let at = |grid: &[f32]| {
            let top = grid[ya * self.width + xa] * (1.0 - tx) + grid[ya * self.width + xb] * tx;
            let bot = grid[yb * self.width + xa] * (1.0 - tx) + grid[yb * self.width + xb] * tx;
            top * (1.0 - ty) + bot * ty
        };
        (at(&self.u), at(&self.v))
    }
}

/// Wind speed (m/s) and meteorological direction (degrees the wind blows FROM).
pub fn speed_and_direction(u: f32, v: f32) -> (f32, f32) {
    let speed = u.hypot(v);
    let from = (u.atan2(v).to_degrees() + 180.0).rem_euclid(360.0);
    (speed, from)
}

pub trait WindSource {
    fn name(&self) -> &str;
    /// Bring the field up to date for simulated time `unix`.
    fn update(&mut self, unix: f64);
    fn field(&self) -> &WindField;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bilinear_sampling_and_wrap() {
        let mut f = WindField::new(4, 3); // lon -180, -90, 0, 90; lat 90, 0, -90
        f.u[4] = 10.0; // row 1 (lat 0), col 0 (lon -180)
        f.u[7] = 20.0; // row 1, col 3 (lon 90)
        assert_eq!(f.sample(LatLon::new(0.0, -180.0)).0, 10.0);
        // Halfway between lon 90 and lon 180 (= -180): wraps around.
        assert!((f.sample(LatLon::new(0.0, 135.0)).0 - 15.0).abs() < 1e-4);
        // Halfway to lat 45: half of 10.
        assert!((f.sample(LatLon::new(45.0, -180.0)).0 - 5.0).abs() < 1e-4);
    }

    #[test]
    fn direction_convention() {
        // Westerly wind (blowing towards the east) comes FROM 270°.
        let (s, d) = speed_and_direction(5.0, 0.0);
        assert!((s - 5.0).abs() < 1e-5 && (d - 270.0).abs() < 1e-3);
        // Northerly (blowing south) comes from 0°.
        assert!(speed_and_direction(0.0, -3.0).1.abs() < 1e-3);
    }
}
