//! A small hand-made network of sea lanes: ports, capes, straits and canals.
//! Routes between ports are shortest paths (Dijkstra) over great-circle edges, then densified.
//! A unit test checks that no open-water edge crosses land in the Natural Earth mask.

use crate::geo::LatLon;
use std::collections::BinaryHeap;

/// Edge type: `Open` edges are checked against the land mask in tests; `Narrow` ones are
/// canals and straits narrower than the 1:110m data can resolve.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EdgeKind {
    Open,
    Narrow,
}

pub struct Node {
    pub name: &'static str,
    pub pos: LatLon,
    pub is_port: bool,
}

const fn port(name: &'static str, lat: f32, lon: f32) -> Node {
    Node {
        name,
        pos: LatLon::new(lat, lon),
        is_port: true,
    }
}

const fn sea(name: &'static str, lat: f32, lon: f32) -> Node {
    Node {
        name,
        pos: LatLon::new(lat, lon),
        is_port: false,
    }
}

/// Port positions are slightly offshore (approach points), so routes start at sea.
pub const NODES: &[Node] = &[
    // --- Ports
    port("Rotterdam", 52.0, 3.9),
    port("Hamburg", 54.1, 8.2),
    port("Genoa", 44.2, 8.9),
    port("Jeddah", 21.45, 38.95),
    port("Jebel Ali", 25.2, 54.9),
    port("Ras Tanura", 26.8, 50.4),
    port("Mumbai", 18.85, 72.6),
    port("Colombo", 6.95, 79.7),
    port("Singapore", 1.15, 103.8),
    port("Hong Kong", 22.1, 114.3),
    port("Shanghai", 30.9, 122.6),
    port("Busan", 34.9, 129.15),
    port("Tokyo", 34.75, 139.7),
    port("Los Angeles", 33.6, -118.4),
    port("Houston", 29.2, -94.6),
    port("New York", 40.4, -73.7),
    port("Santos", -24.1, -46.3),
    port("Lagos", 6.2, 3.4),
    port("Cape Town", -33.9, 18.2),
    port("Durban", -29.9, 31.3),
    port("Fremantle", -32.05, 115.6),
    port("Sydney", -33.85, 151.45),
    // --- Europe / Mediterranean
    sea("North Sea", 53.8, 4.5),
    sea("Dover Strait", 51.05, 1.6),
    sea("English Channel", 50.55, 0.6),
    sea("Channel West", 49.3, -5.5),
    sea("Finisterre", 43.3, -10.0),
    sea("Cape St Vincent", 36.9, -9.6),
    sea("Gibraltar W", 35.95, -6.3),
    sea("Gibraltar E", 36.05, -4.9),
    sea("Alboran", 36.3, -2.5),
    sea("South Sardinia", 38.2, 8.3),
    sea("West Sardinia", 41.0, 7.5),
    sea("Sicily Channel", 37.0, 11.6),
    sea("Ionian", 35.8, 18.0),
    sea("South Crete", 34.3, 24.0),
    sea("Port Said", 31.6, 32.3),
    // --- Suez / Red Sea / Arabian Sea
    sea("Suez", 29.9, 32.55),
    sea("Red Sea North", 27.5, 34.0),
    sea("Red Sea", 20.0, 38.6),
    sea("Bab el-Mandeb", 12.6, 43.35),
    sea("Gulf of Aden", 12.2, 46.0),
    sea("Guardafui", 12.6, 51.8),
    sea("Arabian Sea", 14.0, 60.0),
    sea("Gulf of Oman", 23.0, 60.5),
    sea("Oman Sea West", 24.9, 57.6),
    sea("Hormuz", 26.55, 56.6),
    sea("Gulf East", 26.4, 55.6),
    sea("Gulf Central", 26.1, 53.5),
    sea("Lakshadweep", 11.0, 72.0),
    // --- Indian Ocean / SE Asia
    sea("Dondra Head", 5.4, 80.6),
    sea("Andaman", 6.2, 94.5),
    sea("Malacca North", 5.5, 97.8),
    sea("Malacca", 3.2, 100.6),
    sea("Malacca South", 2.0, 102.0),
    sea("Singapore West", 1.05, 103.45),
    sea("Singapore East", 1.4, 104.6),
    sea("South China Sea", 10.0, 110.0),
    sea("Shantou", 22.5, 116.5),
    sea("Taiwan Strait", 24.2, 119.6),
    sea("East China Sea", 27.5, 122.0),
    sea("Jeju South", 32.6, 127.5),
    sea("Korea Strait", 34.3, 128.9),
    sea("South Kyushu", 29.6, 130.5),
    sea("South Shikoku", 32.5, 134.3),
    sea("East of Japan", 34.0, 142.0),
    sea("South Indian", -30.0, 60.0),
    // --- Southern Africa / South Atlantic
    sea("Agulhas", -35.0, 25.0),
    sea("Cape of Good Hope", -35.5, 19.5),
    sea("East London", -33.5, 28.5),
    sea("South Atlantic", -25.0, 11.0),
    sea("Gulf of Guinea", 3.0, 3.0),
    sea("Cape Palmas", 3.5, -9.0),
    sea("Dakar", 14.5, -18.3),
    sea("Bissagos", 11.0, -18.0),
    sea("Canaries West", 29.5, -19.5),
    sea("Cape Verde", 14.0, -27.0),
    sea("Brazil Northeast", -8.0, -34.0),
    sea("Abrolhos", -18.0, -37.5),
    sea("Cabo Frio", -23.5, -41.0),
    // --- North Atlantic / Americas
    sea("South of Azores", 36.0, -30.0),
    sea("Grand Banks", 41.5, -50.0),
    sea("Cape Hatteras", 33.0, -75.0),
    sea("Florida Strait East", 26.0, -79.6),
    sea("Florida Strait", 23.9, -81.5),
    sea("Gulf of Mexico", 25.5, -88.0),
    sea("Yucatan Channel", 21.8, -86.0),
    sea("Western Caribbean", 16.5, -81.0),
    sea("Caribbean", 14.0, -74.0),
    sea("Mona Passage", 18.4, -67.75),
    sea("Colon", 9.45, -79.95),
    sea("Balboa", 8.8, -79.5),
    sea("Gulf of Panama", 6.6, -79.7),
    sea("Costa Rica", 8.5, -87.0),
    sea("Tehuantepec", 14.5, -95.0),
    sea("Cabo San Lucas", 22.0, -110.5),
    sea("Cabo Corrientes", 19.0, -106.5),
    sea("Southern California", 33.3, -121.0),
    sea("Baja", 27.0, -116.5),
    // --- Australia
    sea("Cape Naturaliste", -33.3, 114.6),
    sea("Cape Leeuwin", -35.5, 115.0),
    sea("Great Australian Bight", -37.0, 130.0),
    sea("South Tasmania", -45.0, 147.0),
    sea("East Tasmania", -43.5, 149.0),
];

use EdgeKind::{Narrow, Open};

pub const EDGES: &[(&str, &str, EdgeKind)] = &[
    // Europe
    ("Rotterdam", "North Sea", Open),
    ("North Sea", "Hamburg", Open),
    ("North Sea", "Dover Strait", Open),
    ("Rotterdam", "Dover Strait", Narrow),
    ("Dover Strait", "English Channel", Open),
    ("English Channel", "Channel West", Open),
    ("Channel West", "Finisterre", Open),
    ("Finisterre", "Cape St Vincent", Open),
    ("Cape St Vincent", "Gibraltar W", Open),
    ("Gibraltar W", "Gibraltar E", Narrow),
    ("Gibraltar E", "Alboran", Open),
    ("Alboran", "South Sardinia", Open),
    ("Alboran", "West Sardinia", Open),
    ("West Sardinia", "Genoa", Open),
    ("South Sardinia", "West Sardinia", Open),
    ("South Sardinia", "Sicily Channel", Open),
    ("Sicily Channel", "Ionian", Open),
    ("Ionian", "South Crete", Open),
    ("South Crete", "Port Said", Open),
    // Suez, Red Sea, Arabian Sea, Gulf
    ("Port Said", "Suez", Narrow),
    ("Suez", "Red Sea North", Narrow),
    ("Red Sea North", "Red Sea", Open),
    ("Red Sea", "Jeddah", Open),
    ("Red Sea", "Bab el-Mandeb", Open),
    ("Bab el-Mandeb", "Gulf of Aden", Narrow),
    ("Gulf of Aden", "Guardafui", Open),
    ("Guardafui", "Arabian Sea", Open),
    ("Arabian Sea", "Gulf of Oman", Open),
    ("Gulf of Oman", "Oman Sea West", Open),
    ("Oman Sea West", "Hormuz", Open),
    ("Hormuz", "Gulf East", Open),
    ("Gulf East", "Jebel Ali", Open),
    ("Gulf East", "Gulf Central", Open),
    ("Gulf Central", "Ras Tanura", Open),
    ("Arabian Sea", "Mumbai", Open),
    ("Gulf of Oman", "Mumbai", Open),
    ("Arabian Sea", "Dondra Head", Open),
    ("Mumbai", "Lakshadweep", Open),
    ("Lakshadweep", "Dondra Head", Open),
    ("Dondra Head", "Colombo", Open),
    // Indian Ocean, Malacca, East Asia
    ("Dondra Head", "Andaman", Open),
    ("Andaman", "Malacca North", Open),
    ("Malacca North", "Malacca", Narrow),
    ("Malacca", "Malacca South", Narrow),
    ("Malacca South", "Singapore West", Narrow),
    ("Singapore West", "Singapore", Narrow),
    ("Singapore", "Singapore East", Narrow),
    ("Singapore West", "Singapore East", Narrow),
    ("Singapore East", "South China Sea", Open),
    ("South China Sea", "Hong Kong", Open),
    ("Hong Kong", "Shantou", Open),
    ("South China Sea", "Shantou", Open),
    ("Shantou", "Taiwan Strait", Open),
    ("Taiwan Strait", "East China Sea", Open),
    ("East China Sea", "Shanghai", Open),
    ("Shanghai", "Jeju South", Open),
    ("East China Sea", "Jeju South", Open),
    ("Jeju South", "Korea Strait", Open),
    ("Korea Strait", "Busan", Open),
    ("Jeju South", "South Kyushu", Open),
    ("South Kyushu", "South Shikoku", Open),
    ("South Shikoku", "Tokyo", Open),
    ("Tokyo", "East of Japan", Open),
    ("South Shikoku", "East of Japan", Open),
    ("South Indian", "Dondra Head", Open),
    ("South Indian", "Fremantle", Open),
    ("Dondra Head", "Fremantle", Open),
    ("South Indian", "Cape Leeuwin", Open),
    ("Dondra Head", "Cape Leeuwin", Open),
    // Pacific
    ("East of Japan", "Southern California", Open),
    ("Southern California", "Los Angeles", Open),
    ("Southern California", "Baja", Open),
    ("Los Angeles", "Baja", Open),
    ("Baja", "Cabo San Lucas", Open),
    ("Cabo San Lucas", "Cabo Corrientes", Open),
    ("Cabo Corrientes", "Tehuantepec", Open),
    ("Tehuantepec", "Costa Rica", Open),
    ("Costa Rica", "Gulf of Panama", Open),
    ("Gulf of Panama", "Balboa", Open),
    ("Balboa", "Colon", Narrow),
    // Caribbean, Gulf of Mexico, North Atlantic
    ("Colon", "Caribbean", Open),
    ("Colon", "Western Caribbean", Open),
    ("Western Caribbean", "Yucatan Channel", Open),
    ("Yucatan Channel", "Gulf of Mexico", Open),
    ("Gulf of Mexico", "Houston", Open),
    ("Gulf of Mexico", "Florida Strait", Open),
    ("Florida Strait", "Florida Strait East", Narrow),
    ("Florida Strait East", "Cape Hatteras", Open),
    ("Cape Hatteras", "New York", Open),
    ("Caribbean", "Mona Passage", Open),
    ("Mona Passage", "New York", Open),
    ("Mona Passage", "South of Azores", Open),
    ("Cape Hatteras", "South of Azores", Open),
    ("New York", "Grand Banks", Open),
    ("New York", "South of Azores", Open),
    ("Grand Banks", "Channel West", Open),
    ("South of Azores", "Gibraltar W", Open),
    ("South of Azores", "Cape St Vincent", Open),
    // Africa, South Atlantic
    ("Cape St Vincent", "Canaries West", Open),
    ("Canaries West", "Dakar", Open),
    ("Canaries West", "Cape Verde", Open),
    ("Dakar", "Bissagos", Open),
    ("Bissagos", "Cape Palmas", Open),
    ("Cape Palmas", "Gulf of Guinea", Open),
    ("Gulf of Guinea", "Lagos", Open),
    ("Gulf of Guinea", "South Atlantic", Open),
    ("South Atlantic", "Cape Town", Open),
    ("South Atlantic", "Cape of Good Hope", Open),
    ("Cabo Frio", "Cape of Good Hope", Open),
    ("Cape Town", "Cape of Good Hope", Open),
    ("Cape of Good Hope", "Agulhas", Open),
    ("Agulhas", "East London", Open),
    ("East London", "Durban", Open),
    ("Agulhas", "South Indian", Open),
    ("Cape Verde", "Brazil Northeast", Open),
    ("Brazil Northeast", "Abrolhos", Open),
    ("Abrolhos", "Cabo Frio", Open),
    ("Cabo Frio", "Santos", Open),
    ("Cabo Frio", "Cape Town", Open),
    ("Cape Verde", "Caribbean", Open),
    // Australia
    ("Fremantle", "Cape Naturaliste", Open),
    ("Cape Naturaliste", "Cape Leeuwin", Open),
    ("Cape Leeuwin", "Great Australian Bight", Open),
    ("Great Australian Bight", "South Tasmania", Open),
    ("South Tasmania", "East Tasmania", Open),
    ("East Tasmania", "Sydney", Open),
];

pub fn node_index(name: &str) -> Option<usize> {
    NODES.iter().position(|n| n.name == name)
}

pub fn port_names() -> impl Iterator<Item = &'static str> {
    NODES.iter().filter(|n| n.is_port).map(|n| n.name)
}

/// Shortest waypoint path between two nodes (by great-circle length).
pub fn waypoint_path(from: &str, to: &str) -> Option<Vec<usize>> {
    let (src, dst) = (node_index(from)?, node_index(to)?);
    let n = NODES.len();
    let mut adj: Vec<Vec<(usize, f32)>> = vec![Vec::new(); n];
    for &(a, b, _) in EDGES {
        let (ia, ib) = (node_index(a)?, node_index(b)?);
        let d = NODES[ia].pos.distance_nm(NODES[ib].pos);
        adj[ia].push((ib, d));
        adj[ib].push((ia, d));
    }

    #[derive(PartialEq)]
    struct State(f32, usize);
    impl Eq for State {}
    impl Ord for State {
        fn cmp(&self, o: &Self) -> std::cmp::Ordering {
            o.0.total_cmp(&self.0) // min-heap
        }
    }
    impl PartialOrd for State {
        fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(o))
        }
    }

    let mut dist = vec![f32::INFINITY; n];
    let mut prev = vec![usize::MAX; n];
    let mut heap = BinaryHeap::new();
    dist[src] = 0.0;
    heap.push(State(0.0, src));
    while let Some(State(d, u)) = heap.pop() {
        if u == dst {
            break;
        }
        if d > dist[u] {
            continue;
        }
        for &(v, w) in &adj[u] {
            // Don't route *through* other ports.
            if v != dst && NODES[v].is_port {
                continue;
            }
            let nd = d + w;
            if nd < dist[v] {
                dist[v] = nd;
                prev[v] = u;
                heap.push(State(nd, v));
            }
        }
    }
    if !dist[dst].is_finite() {
        return None;
    }
    let mut path = vec![dst];
    while *path.last().unwrap() != src {
        path.push(prev[*path.last().unwrap()]);
    }
    path.reverse();
    Some(path)
}

/// Densify a waypoint polyline along great circles, with points at most `step_nm` apart.
pub fn densify(points: &[LatLon], step_nm: f32) -> Vec<LatLon> {
    let mut out = Vec::new();
    for w in points.windows(2) {
        let n = (w[0].distance_nm(w[1]) / step_nm).ceil().max(1.0) as usize;
        for i in 0..n {
            out.push(w[0].interpolate(w[1], i as f32 / n as f32));
        }
    }
    if let Some(&last) = points.last() {
        out.push(last);
    }
    out
}

/// A ready-to-sail route between two ports (densified to ~50 nm steps).
pub fn route(from: &str, to: &str) -> Option<Vec<LatLon>> {
    let path = waypoint_path(from, to)?;
    let pts: Vec<LatLon> = path.iter().map(|&i| NODES[i].pos).collect();
    Some(densify(&pts, 50.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::land;

    #[test]
    fn graph_is_consistent() {
        for &(a, b, _) in EDGES {
            assert!(node_index(a).is_some(), "unknown node {a}");
            assert!(node_index(b).is_some(), "unknown node {b}");
        }
        // Every port can reach every other port.
        let ports: Vec<_> = port_names().collect();
        for a in &ports {
            for b in &ports {
                if a != b {
                    assert!(waypoint_path(a, b).is_some(), "no route {a} -> {b}");
                }
            }
        }
    }

    #[test]
    fn suez_and_panama_are_used() {
        let names = |p: Vec<usize>| p.iter().map(|&i| NODES[i].name).collect::<Vec<_>>();
        let sr = names(waypoint_path("Singapore", "Rotterdam").unwrap());
        assert!(sr.contains(&"Suez"), "{sr:?}");
        let sn = names(waypoint_path("Shanghai", "New York").unwrap());
        assert!(sn.contains(&"Colon"), "{sn:?}");
    }

    /// No open-water edge may cross land (Natural Earth 1:110m, rasterized at 4096×2048).
    #[test]
    fn open_edges_avoid_land() {
        let (w, h) = (4096usize, 2048usize);
        let mask = land::rasterize(&land::land_polygons().unwrap(), w as u32, h as u32);
        let is_land = |p: LatLon| {
            let c = (((p.lon + 180.0) / 360.0 * w as f32) as usize).min(w - 1);
            let r = (((90.0 - p.lat) / 180.0 * h as f32) as usize).min(h - 1);
            mask.coverage[r * w + c] >= 128
        };
        let mut failures = Vec::new();
        for &(a, b, kind) in EDGES {
            if kind != EdgeKind::Open {
                continue;
            }
            let (na, nb) = (&NODES[node_index(a).unwrap()], &NODES[node_index(b).unwrap()]);
            let len = na.pos.distance_nm(nb.pos);
            let steps = (len / 2.0).ceil() as usize; // every ~2 nm
            for i in 0..=steps {
                let d = len * i as f32 / steps as f32;
                // Ports are approach points near the coast: allow 10 nm of slack around them.
                if (na.is_port && d < 10.0) || (nb.is_port && len - d < 10.0) {
                    continue;
                }
                let p = na.pos.interpolate(nb.pos, i as f32 / steps as f32);
                if is_land(p) {
                    failures.push(format!("{a} -> {b}: land at {:.2}, {:.2}", p.lat, p.lon));
                    break;
                }
            }
        }
        assert!(failures.is_empty(), "\n{}", failures.join("\n"));
    }
}
