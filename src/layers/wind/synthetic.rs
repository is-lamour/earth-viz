//! Synthetic global wind: zonal bands (trades, westerlies, polar easterlies), meanders,
//! a few drifting cyclones, and weaker wind over land. For development before real data.

use super::{WindField, WindSource};
use crate::geo::EARTH_RADIUS_KM;
#[cfg(test)]
use crate::geo::LatLon;

/// Recompute the grid when simulated time moved at least this much.
const RECOMPUTE_EVERY_SECS: f64 = 15.0 * 60.0;

struct Cyclone {
    /// Position at t = 0.
    lat: f32,
    lon: f32,
    /// Drift, degrees per day (east, north).
    drift: (f32, f32),
    radius_km: f32,
    max_speed: f32,
}

const CYCLONES: &[Cyclone] = &[
    // North Atlantic low, drifting east.
    Cyclone { lat: 55.0, lon: -30.0, drift: (8.0, 0.5), radius_km: 900.0, max_speed: 22.0 },
    // North Pacific low.
    Cyclone { lat: 48.0, lon: 170.0, drift: (7.0, 0.3), radius_km: 1000.0, max_speed: 20.0 },
    // Western Pacific typhoon, drifting west-northwest.
    Cyclone { lat: 17.0, lon: 135.0, drift: (-3.0, 1.0), radius_km: 450.0, max_speed: 35.0 },
    // Southern Ocean lows (clockwise in the south), drifting east.
    Cyclone { lat: -52.0, lon: 40.0, drift: (10.0, 0.0), radius_km: 1100.0, max_speed: 24.0 },
    Cyclone { lat: -55.0, lon: -100.0, drift: (10.0, -0.2), radius_km: 1000.0, max_speed: 22.0 },
    // South Indian Ocean cyclone.
    Cyclone { lat: -17.0, lon: 70.0, drift: (-2.0, -0.8), radius_km: 400.0, max_speed: 30.0 },
];

pub struct SyntheticWind {
    field: WindField,
    /// Land coverage (0..255), equirectangular, row 0 = north; used to slow wind over land.
    land: Vec<u8>,
    land_w: usize,
    land_h: usize,
    computed_for: Option<f64>,
}

impl SyntheticWind {
    pub fn new(land: &crate::data::land::LandTexture) -> Self {
        Self {
            field: WindField::new(360, 181),
            land: land.coverage.clone(),
            land_w: land.width as usize,
            land_h: land.height as usize,
            computed_for: None,
        }
    }

    fn land_fraction(&self, lat: f32, lon: f32) -> f32 {
        let c = (((lon + 180.0) / 360.0 * self.land_w as f32) as usize).min(self.land_w - 1);
        let r = (((90.0 - lat) / 180.0 * self.land_h as f32) as usize).min(self.land_h - 1);
        self.land[r * self.land_w + c] as f32 / 255.0
    }

    /// Wind at a point and time (days since the UNIX epoch), m/s.
    fn wind_at(&self, lat: f32, lon: f32, days: f32) -> (f32, f32) {
        let phi = lat.to_radians();
        let lam = lon.to_radians();
        let taper = phi.cos();

        let (mut u, mut v) = zonal_bands(lat);

        // Slow meanders (Rossby-like waves) moving east.
        let wave = (4.0 * lam - 0.6 * days).sin() * (3.0 * phi).cos();
        let wave2 = (7.0 * lam + 2.0 * phi + 0.9 * days).cos();
        u += 2.5 * wave * taper;
        v += 3.0 * (4.0 * lam - 0.6 * days + 1.0).cos() * (2.0 * phi).sin().abs() + 1.2 * wave2 * taper;

        // Cyclones: counter-clockwise in the north, clockwise in the south.
        for c in CYCLONES {
            let clat = (c.lat + c.drift.1 * days).clamp(-70.0, 70.0);
            let clon = (c.lon + c.drift.0 * days + 540.0).rem_euclid(360.0) - 180.0;
            let mut dlon = lon - clon;
            dlon = (dlon + 540.0).rem_euclid(360.0) - 180.0;
            let dx = dlon.to_radians() * clat.to_radians().cos() * EARTH_RADIUS_KM;
            let dy = (lat - clat).to_radians() * EARTH_RADIUS_KM;
            let r = dx.hypot(dy);
            if r > c.radius_km * 4.0 || r < 1.0 {
                continue;
            }
            let x = r / c.radius_km;
            let vt = c.max_speed * x * (1.0 - x).exp(); // peaks at r = radius
            let spin = if clat >= 0.0 { 1.0 } else { -1.0 };
            // Tangential direction plus slight inflow towards the center.
            u += vt * (-dy / r * spin - 0.25 * dx / r);
            v += vt * (dx / r * spin - 0.25 * dy / r);
        }

        // Friction over land.
        let k = 1.0 - 0.45 * self.land_fraction(lat, lon);
        (u * k, v * k)
    }

    fn recompute(&mut self, unix: f64) {
        let days = (unix / 86_400.0 % 3650.0) as f32;
        let (w, h) = (self.field.width, self.field.height);
        for row in 0..h {
            let lat = self.field.lat_of_row(row);
            for col in 0..w {
                let lon = self.field.lon_of_col(col);
                let (u, v) = self.wind_at(lat, lon, days);
                self.field.u[row * w + col] = u;
                self.field.v[row * w + col] = v;
            }
        }
        self.field.valid_time = unix;
        self.computed_for = Some(unix);
    }

    /// Analytic value (for tests).
    #[cfg(test)]
    fn exact(&self, p: LatLon, unix: f64) -> (f32, f32) {
        self.wind_at(p.lat, p.lon, (unix / 86_400.0 % 3650.0) as f32)
    }
}

/// Mean surface circulation by latitude: easterly trades (0-28°) blowing towards the
/// equator, westerlies (28-62°) with a poleward component, polar easterlies (62-90°).
fn zonal_bands(lat: f32) -> (f32, f32) {
    use std::f32::consts::PI;
    let a = lat.abs();
    let hemi = lat.signum();
    if a < 28.0 {
        let k = (a / 28.0 * PI).sin();
        (-6.5 * k, -3.0 * hemi * k)
    } else if a < 62.0 {
        let k = ((a - 28.0) / 34.0 * PI).sin();
        (9.0 * k, 1.5 * hemi * k)
    } else {
        let k = ((a - 62.0) / 28.0 * PI).sin();
        (-4.0 * k, -hemi * k)
    }
}

impl WindSource for SyntheticWind {
    fn name(&self) -> &str {
        "synthetic"
    }

    fn update(&mut self, unix: f64) {
        if self.computed_for.is_none_or(|t| (unix - t).abs() >= RECOMPUTE_EVERY_SECS) {
            self.recompute(unix);
        }
    }

    fn field(&self) -> &WindField {
        &self.field
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::land;
    use crate::layers::wind::WindSource;

    fn source() -> SyntheticWind {
        let tex = land::rasterize(&land::land_polygons().unwrap(), 720, 360);
        let mut s = SyntheticWind::new(&tex);
        s.update(1.0e9);
        s
    }

    #[test]
    fn has_trades_and_westerlies_and_sane_speeds() {
        let s = source();
        let f = s.field();
        // Zonal mean of u in the trades (10-20°N) is negative, in the westerlies (40-50°S) positive.
        let band_mean = |lat0: f32, lat1: f32| {
            let mut sum = 0.0;
            let mut n = 0;
            for row in 0..f.height {
                let lat = f.lat_of_row(row);
                if lat >= lat0 && lat <= lat1 {
                    for col in 0..f.width {
                        sum += f.u[row * f.width + col];
                        n += 1;
                    }
                }
            }
            sum / n as f32
        };
        assert!(band_mean(10.0, 20.0) < -1.0);
        assert!(band_mean(-50.0, -40.0) > 1.0);
        let max = f.u.iter().zip(&f.v).map(|(u, v)| u.hypot(*v)).fold(0.0, f32::max);
        assert!(max > 15.0 && max < 60.0, "max speed {max}");
    }

    #[test]
    fn grid_sampling_matches_analytic_field() {
        let s = source();
        // Over open ocean, bilinear sampling of the 1° grid is close to the exact value.
        let p = LatLon::new(-35.3, -20.6);
        let (gu, gv) = s.field().sample(p);
        let (eu, ev) = s.exact(p, 1.0e9);
        assert!((gu - eu).abs() < 0.5 && (gv - ev).abs() < 0.5, "{gu},{gv} vs {eu},{ev}");
    }
}
