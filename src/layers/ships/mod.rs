//! Ships layer: data model and the source abstraction.
//!
//! `ShipSource` hides where ships come from. `TestShips` simulates ships on sea lanes;
//! a real AIS feed (e.g. AISStream.io over WebSocket) can later implement the same trait.

pub mod sea_routes;
pub mod test_ships;

use crate::geo::LatLon;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShipKind {
    Container,
    Tanker,
    Bulk,
    Lng,
}

impl ShipKind {
    pub fn label(self) -> &'static str {
        match self {
            ShipKind::Container => "Container ship",
            ShipKind::Tanker => "Oil tanker",
            ShipKind::Bulk => "Bulk carrier",
            ShipKind::Lng => "LNG carrier",
        }
    }

    /// Display color (sRGB, 0..255).
    pub fn color(self) -> [u8; 3] {
        match self {
            ShipKind::Container => [80, 200, 255],
            ShipKind::Tanker => [255, 110, 90],
            ShipKind::Bulk => [240, 200, 90],
            ShipKind::Lng => [170, 140, 255],
        }
    }

    pub const ALL: [ShipKind; 4] = [
        ShipKind::Container,
        ShipKind::Tanker,
        ShipKind::Bulk,
        ShipKind::Lng,
    ];
}

pub struct Ship {
    pub id: u32,
    pub name: String,
    pub kind: ShipKind,
    /// Planned route (densified great-circle polyline). Empty for AIS ships without a plan.
    pub route: Vec<LatLon>,
    pub speed_kn: f32,
    /// Fraction of the route already sailed, 0..1.
    pub progress: f32,
    pub from: String,
    pub to: String,
    /// Current position and course over ground (degrees from north).
    pub position: LatLon,
    pub heading_deg: f32,
    /// Hours left in port before departing again (0 while sailing).
    pub dwell_hours: f32,
    /// Cumulative distance along `route`, nm (same length as `route`).
    cumulative_nm: Vec<f32>,
}

impl Ship {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: u32,
        name: String,
        kind: ShipKind,
        route: Vec<LatLon>,
        speed_kn: f32,
        progress: f32,
        from: String,
        to: String,
    ) -> Self {
        let mut s = Ship {
            id,
            name,
            kind,
            route: Vec::new(),
            speed_kn,
            progress,
            from,
            to,
            position: LatLon::default(),
            heading_deg: 0.0,
            dwell_hours: 0.0,
            cumulative_nm: Vec::new(),
        };
        s.set_route(route);
        s
    }

    pub fn set_route(&mut self, route: Vec<LatLon>) {
        let mut acc = 0.0;
        self.cumulative_nm = Vec::with_capacity(route.len());
        for (i, p) in route.iter().enumerate() {
            if i > 0 {
                acc += route[i - 1].distance_nm(*p);
            }
            self.cumulative_nm.push(acc);
        }
        self.route = route;
        self.update_position();
    }

    pub fn cumulative_nm(&self) -> &[f32] {
        &self.cumulative_nm
    }

    pub fn route_length_nm(&self) -> f32 {
        self.cumulative_nm.last().copied().unwrap_or(0.0)
    }

    pub fn sailed_nm(&self) -> f32 {
        self.progress * self.route_length_nm()
    }

    pub fn remaining_nm(&self) -> f32 {
        self.route_length_nm() - self.sailed_nm()
    }

    /// Hours to arrival at the current speed (None when stopped or in port).
    pub fn eta_hours(&self) -> Option<f32> {
        (self.speed_kn > 0.1 && self.dwell_hours <= 0.0).then(|| self.remaining_nm() / self.speed_kn)
    }

    /// Sail for `hours`. Returns true when the ship reached the end of its route.
    pub fn advance(&mut self, hours: f32) -> bool {
        let len = self.route_length_nm();
        if len <= 0.0 {
            return false;
        }
        self.progress = (self.progress + self.speed_kn * hours / len).min(1.0);
        self.update_position();
        self.progress >= 1.0
    }

    fn update_position(&mut self) {
        let n = self.route.len();
        if n == 0 {
            return;
        }
        if n == 1 {
            self.position = self.route[0];
            return;
        }
        let d = self.sailed_nm();
        // Segment i spans cumulative[i]..cumulative[i+1].
        let i = self
            .cumulative_nm
            .partition_point(|&c| c <= d)
            .clamp(1, n - 1)
            - 1;
        let (c0, c1) = (self.cumulative_nm[i], self.cumulative_nm[i + 1]);
        let f = if c1 > c0 { (d - c0) / (c1 - c0) } else { 0.0 };
        let (a, b) = (self.route[i], self.route[i + 1]);
        self.position = a.interpolate(b, f.clamp(0.0, 1.0));
        self.heading_deg = if f < 0.999 {
            self.position.bearing_to(b)
        } else {
            a.bearing_to(b)
        };
    }
}

/// Where ships come from: a simulator now, a live AIS feed later.
pub trait ShipSource {
    /// Human-readable source name for the UI.
    fn name(&self) -> &str;
    /// Advance by `sim_dt_secs` of simulated time (a live feed would poll its socket here).
    fn update(&mut self, sim_dt_secs: f64);
    fn ships(&self) -> &[Ship];
    /// Incremented whenever any route changes, so renderers know to rebuild route geometry.
    fn routes_version(&self) -> u64;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ship_moves_along_route() {
        let route = sea_routes::densify(&[LatLon::new(0.0, 0.0), LatLon::new(0.0, 10.0)], 50.0);
        let mut s = Ship::new(1, "T".into(), ShipKind::Bulk, route, 12.0, 0.0, "A".into(), "B".into());
        let len = s.route_length_nm();
        assert!((len - 600.0).abs() < 2.0, "{len}");
        assert!((s.heading_deg - 90.0).abs() < 0.5);
        // Half way after len/2/12 hours.
        let arrived = s.advance(len / 2.0 / 12.0);
        assert!(!arrived);
        assert!((s.position.lon - 5.0).abs() < 0.05, "{:?}", s.position);
        assert!(s.advance(1000.0));
        assert!((s.position.lon - 10.0).abs() < 1e-3);
    }
}
