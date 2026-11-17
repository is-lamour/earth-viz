//! Wind flow particles (CPU simulation; drawn by the GPU as instanced trail segments).
//!
//! Particles live in a spherical cap around the camera center that roughly covers the view,
//! so density stays constant at any zoom. Their on-screen speed is independent of zoom:
//! displacement is scaled by the current degrees-per-pixel.

use super::WindField;
use crate::geo::LatLon;
use glam::Vec3;

/// Trail points per particle (the head is the current position).
pub const TRAIL_LEN: usize = 8;
/// A new trail point is recorded this often (seconds of real time).
const TRAIL_STEP_SECS: f32 = 0.06;

#[derive(Clone)]
pub struct Particle {
    /// trail[0] = current position (head), then older points.
    pub trail: [LatLon; TRAIL_LEN],
    /// Number of valid trail points (1..=TRAIL_LEN).
    pub len: usize,
    pub age: f32,
    pub max_age: f32,
    /// Wind speed at the head, m/s.
    pub speed: f32,
    since_point: f32,
}

/// One drawable trail segment.
pub struct Segment {
    pub a: LatLon,
    pub b: LatLon,
    pub speed: f32,
    pub alpha: f32,
}

pub struct Particles {
    pub items: Vec<Particle>,
    rng: u64,
}

pub struct ViewCap {
    pub center: LatLon,
    /// Cap angular radius, radians.
    pub radius: f32,
    /// Degrees of arc per screen pixel at the center.
    pub deg_per_px: f32,
    /// Max |latitude| allowed (the Mercator limit on the flat map).
    pub max_lat: f32,
    /// On-screen speed: pixels per second per m/s of flow (4 for wind, ~40 for currents).
    pub px_per_sec_per_ms: f32,
}

impl Particles {
    pub fn new(count: usize) -> Self {
        let mut p = Self {
            items: Vec::new(),
            rng: 0x9E37_79B9_7F4A_7C15,
        };
        p.items.reserve(count);
        p
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        ((self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32) / (1u64 << 24) as f32
    }

    /// Uniform random point in the cap around the center.
    fn random_in_cap(&mut self, cap: &ViewCap) -> LatLon {
        let cos_r = cap.radius.cos();
        let cos_t = 1.0 - self.rand() * (1.0 - cos_r);
        let sin_t = (1.0 - cos_t * cos_t).max(0.0).sqrt();
        let az = self.rand() * std::f32::consts::TAU;
        // Local basis at the center: east, north, up.
        let up = cap.center.to_xyz();
        let east = Vec3::Y.cross(up).normalize_or(Vec3::X);
        let north = up.cross(east);
        let p = up * cos_t + (east * az.cos() + north * az.sin()) * sin_t;
        let mut ll = LatLon::from_xyz(p);
        ll.lat = ll.lat.clamp(-cap.max_lat, cap.max_lat);
        ll
    }

    fn spawn(&mut self, cap: &ViewCap, random_age: bool) -> Particle {
        let pos = self.random_in_cap(cap);
        let max_age = 2.0 + 3.0 * self.rand();
        Particle {
            trail: [pos; TRAIL_LEN],
            len: 1,
            age: if random_age { self.rand() * max_age } else { 0.0 },
            max_age,
            speed: 0.0,
            since_point: 0.0,
        }
    }

    /// Advance all particles by `dt` real seconds, keeping exactly `count` of them.
    pub fn update(&mut self, field: &WindField, cap: &ViewCap, count: usize, dt: f32) {
        while self.items.len() < count {
            let p = self.spawn(cap, true);
            self.items.push(p);
        }
        self.items.truncate(count);

        let step = cap.px_per_sec_per_ms * cap.deg_per_px * dt;
        let cos_r = cap.radius.cos();
        let center = cap.center.to_xyz();
        for i in 0..self.items.len() {
            let p = &mut self.items[i];
            p.age += dt;
            let head = p.trail[0];
            let out_of_view = head.to_xyz().dot(center) < cos_r;
            if p.age > p.max_age || out_of_view || head.lat.abs() >= cap.max_lat {
                let np = self.spawn(cap, false);
                self.items[i] = np;
                continue;
            }
            let (u, v) = field.sample(head);
            if !(u.is_finite() && v.is_finite()) {
                // No data here (e.g. land for ocean currents): try another spot.
                let np = self.spawn(cap, false);
                self.items[i] = np;
                continue;
            }
            p.speed = u.hypot(v);
            let lat = (head.lat + v * step).clamp(-89.9, 89.9);
            let lon_scale = 1.0 / head.lat.to_radians().cos().max(0.05);
            let lon = (head.lon + u * step * lon_scale + 540.0).rem_euclid(360.0) - 180.0;
            let new_head = LatLon::new(lat, lon);

            p.since_point += dt;
            if p.since_point >= TRAIL_STEP_SECS {
                // Start a new trail point: shift the trail back.
                p.since_point = 0.0;
                p.trail.copy_within(0..TRAIL_LEN - 1, 1);
                p.len = (p.len + 1).min(TRAIL_LEN);
            }
            p.trail[0] = new_head;
        }
    }

    /// Trail segments to draw, newest first per particle, with fading alpha.
    pub fn segments(&self, out: &mut Vec<Segment>) {
        out.clear();
        for p in &self.items {
            // Fade in at birth and out at death.
            let life = (p.age / 0.4).min(1.0) * ((p.max_age - p.age) / 0.6).clamp(0.0, 1.0);
            for k in 1..p.len {
                let fade = 1.0 - (k - 1) as f32 / (TRAIL_LEN - 1) as f32;
                out.push(Segment {
                    a: p.trail[k - 1],
                    b: p.trail[k],
                    speed: p.speed,
                    alpha: life * fade,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particles_follow_the_wind_and_stay_in_view() {
        let mut field = WindField::new(36, 19);
        field.u.iter_mut().for_each(|u| *u = 10.0); // uniform westerly
        let cap = ViewCap {
            center: LatLon::new(0.0, 0.0),
            radius: 0.5,
            deg_per_px: 0.05,
            max_lat: 85.0,
            px_per_sec_per_ms: 4.0,
        };
        let mut ps = Particles::new(500);
        ps.update(&field, &cap, 500, 0.0);
        let before: Vec<f32> = ps.items.iter().map(|p| p.trail[0].lon).collect();
        ps.update(&field, &cap, 500, 0.05);
        let mut moved_east = 0;
        for (p, b) in ps.items.iter().zip(&before) {
            if p.age > 0.0 && p.trail[0].lon > *b {
                moved_east += 1;
            }
            let ang = p.trail[0].to_xyz().dot(cap.center.to_xyz()).acos();
            assert!(ang <= cap.radius + 0.05);
        }
        assert!(moved_east > 400, "{moved_east}");
        let mut segs = Vec::new();
        for _ in 0..20 {
            ps.update(&field, &cap, 500, 0.05);
        }
        ps.segments(&mut segs);
        assert!(!segs.is_empty());
    }
}
