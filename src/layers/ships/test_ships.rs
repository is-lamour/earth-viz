//! Test ship generator: fictional ships on realistic lanes between real ports.

use super::{sea_routes, Ship, ShipKind, ShipSource};

/// Lanes: (from, to, kind). Each lane gets one or more ships.
const LANES: &[(&str, &str, ShipKind)] = &[
    ("Shanghai", "Rotterdam", ShipKind::Container),
    ("Singapore", "Rotterdam", ShipKind::Container),
    ("Hong Kong", "Hamburg", ShipKind::Container),
    ("Shanghai", "Los Angeles", ShipKind::Container),
    ("Busan", "Los Angeles", ShipKind::Container),
    ("Tokyo", "Los Angeles", ShipKind::Container),
    ("Shanghai", "New York", ShipKind::Container),
    ("Rotterdam", "New York", ShipKind::Container),
    ("Hamburg", "New York", ShipKind::Container),
    ("Genoa", "Singapore", ShipKind::Container),
    ("Santos", "Rotterdam", ShipKind::Container),
    ("Colombo", "Jebel Ali", ShipKind::Container),
    ("Singapore", "Sydney", ShipKind::Container),
    ("Ras Tanura", "Singapore", ShipKind::Tanker),
    ("Ras Tanura", "Rotterdam", ShipKind::Tanker),
    ("Ras Tanura", "Tokyo", ShipKind::Tanker),
    ("Jebel Ali", "Mumbai", ShipKind::Tanker),
    ("Houston", "Rotterdam", ShipKind::Tanker),
    ("Lagos", "New York", ShipKind::Tanker),
    ("Lagos", "Rotterdam", ShipKind::Tanker),
    ("Jeddah", "Genoa", ShipKind::Tanker),
    ("Santos", "Shanghai", ShipKind::Bulk),
    ("Fremantle", "Shanghai", ShipKind::Bulk),
    ("Durban", "Rotterdam", ShipKind::Bulk),
    ("Cape Town", "Shanghai", ShipKind::Bulk),
    ("Fremantle", "Busan", ShipKind::Bulk),
    ("Houston", "Tokyo", ShipKind::Lng),
    ("Jebel Ali", "Busan", ShipKind::Lng),
    ("Ras Tanura", "Hamburg", ShipKind::Lng),
];

const NAMES: &[&str] = &[
    "Aurora Bay", "Nordic Crest", "Pacific Lantern", "Silver Albatross", "Coral Meridian",
    "Iron Heron", "Blue Horizon", "Amber Tide", "Polar Wren", "Monsoon Spirit",
    "Granite Gull", "Cobalt Dawn", "Sea Juniper", "Tern Voyager", "Marlin Grace",
    "Kestrel Point", "Ocean Lyric", "Saffron Star", "Harbor Finch", "Atlas Breeze",
    "Jade Current", "Opal Cormorant", "Cedar Wave", "Northern Quill", "Lunar Petrel",
    "Ruby Trident", "Sable Mariner", "Willow Sound", "Zephyr Line", "Onyx Pelican",
    "Pearl Compass", "Topaz Drift", "Ivory Cape", "Echo Harbor", "Falcon Reach",
    "Gale Runner", "Hazel Isle", "Indigo Swell", "Lark Passage", "Misty Fjord",
    "Nimbus Trader", "Orchid Bay", "Pine Navigator", "Quartz Sea", "River Dove",
    "Solstice", "Tidal Ember", "Umber Gannet", "Vela Wind", "Wave Sparrow",
];

/// Hours a ship stays in port before sailing back.
const PORT_DWELL_HOURS: f32 = 12.0;

/// Tiny deterministic PRNG (xorshift64*), so test data is reproducible.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f32()
    }
}

fn speed_range(kind: ShipKind) -> (f32, f32) {
    match kind {
        ShipKind::Container => (16.0, 21.0),
        ShipKind::Tanker => (12.0, 15.0),
        ShipKind::Bulk => (11.0, 14.0),
        ShipKind::Lng => (16.0, 19.0),
    }
}

pub struct TestShips {
    ships: Vec<Ship>,
    version: u64,
}

impl TestShips {
    /// Generate `count` ships spread over the lanes (random direction and progress).
    pub fn new(count: usize, seed: u64) -> Self {
        let mut rng = Rng(seed.max(1));
        let mut ships = Vec::with_capacity(count);
        for i in 0..count {
            let (a, b, kind) = LANES[i % LANES.len()];
            let (from, to) = if rng.f32() < 0.5 { (a, b) } else { (b, a) };
            let Some(route) = sea_routes::route(from, to) else {
                log::warn!("no sea route {from} -> {to}");
                continue;
            };
            let (lo, hi) = speed_range(kind);
            let name = if i < NAMES.len() {
                NAMES[i].to_string()
            } else {
                format!("{} {}", NAMES[i % NAMES.len()], i / NAMES.len() + 1)
            };
            ships.push(Ship::new(
                i as u32 + 1,
                name,
                kind,
                route,
                (rng.range(lo, hi) * 10.0).round() / 10.0,
                rng.range(0.02, 0.98),
                from.to_string(),
                to.to_string(),
            ));
        }
        Self { ships, version: 1 }
    }
}

impl ShipSource for TestShips {
    fn name(&self) -> &str {
        "test generator"
    }

    fn update(&mut self, sim_dt_secs: f64) {
        let hours = (sim_dt_secs / 3600.0) as f32;
        if hours <= 0.0 {
            return;
        }
        for s in &mut self.ships {
            if s.dwell_hours > 0.0 {
                s.dwell_hours -= hours;
                if s.dwell_hours <= 0.0 {
                    // Sail back the way we came.
                    s.dwell_hours = 0.0;
                    let mut route = std::mem::take(&mut s.route);
                    route.reverse();
                    std::mem::swap(&mut s.from, &mut s.to);
                    s.progress = 0.0;
                    s.set_route(route);
                    self.version += 1;
                }
            } else if s.advance(hours) {
                s.dwell_hours = PORT_DWELL_HOURS;
            }
        }
    }

    fn ships(&self) -> &[Ship] {
        &self.ships
    }

    fn routes_version(&self) -> u64 {
        self.version
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_lane_has_a_route() {
        for &(a, b, _) in LANES {
            assert!(sea_routes::route(a, b).is_some(), "{a} -> {b}");
        }
    }

    #[test]
    fn ships_turn_around_in_port() {
        let mut src = TestShips::new(40, 7);
        assert_eq!(src.ships().len(), 40);
        let first_to = src.ships()[0].to.clone();
        let v = src.routes_version();
        // Simulate 120 days in 1-hour steps: every ship arrives and leaves at least once.
        for _ in 0..24 * 120 {
            src.update(3600.0);
        }
        assert!(src.routes_version() > v);
        let s = &src.ships()[0];
        assert!(s.from == first_to || s.to == first_to);
    }
}
