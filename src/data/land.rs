//! Land mask: parse Natural Earth GeoJSON polygons and rasterize them into an
//! equirectangular RGBA texture (land / ocean colors). No image decoding needed.

use anyhow::{Context, Result};
use serde::Deserialize;

const LAND_GEOJSON: &str = include_str!("../../assets/ne_110m_land.geojson");

/// A polygon as a list of rings (first = outer, rest = holes), each ring as (lon, lat) degrees.
pub type Polygon = Vec<Vec<[f64; 2]>>;

#[derive(Deserialize)]
struct FeatureCollection {
    features: Vec<Feature>,
}

#[derive(Deserialize)]
struct Feature {
    geometry: Geometry,
}

#[derive(Deserialize)]
#[serde(tag = "type", content = "coordinates")]
enum Geometry {
    Polygon(Polygon),
    MultiPolygon(Vec<Polygon>),
    #[serde(other)]
    Other,
}

/// Parse the embedded land polygons.
pub fn land_polygons() -> Result<Vec<Polygon>> {
    let fc: FeatureCollection =
        serde_json::from_str(LAND_GEOJSON).context("parsing ne_110m_land.geojson")?;
    let mut out = Vec::new();
    for f in fc.features {
        match f.geometry {
            Geometry::Polygon(p) => out.push(p),
            Geometry::MultiPolygon(ps) => out.extend(ps),
            Geometry::Other => {}
        }
    }
    Ok(out)
}

pub struct LandTexture {
    pub width: u32,
    pub height: u32,
    /// RGBA8, row 0 = north (lat +90), column 0 = lon -180.
    pub rgba: Vec<u8>,
}

pub const OCEAN_RGBA: [u8; 4] = [22, 58, 102, 255];
pub const LAND_RGBA: [u8; 4] = [86, 128, 70, 255];
pub const ICE_RGBA: [u8; 4] = [225, 232, 238, 255];

/// Rasterize polygons with an even-odd scanline fill (per polygon, so holes work).
/// A small 2x vertical supersampling softens the coastline.
pub fn rasterize(polys: &[Polygon], width: u32, height: u32) -> LandTexture {
    let (w, h) = (width as usize, height as usize);
    // Coverage per pixel in [0, SAMPLES].
    const SAMPLES: u8 = 2;
    let mut cover = vec![0u8; w * h];
    let mut xs: Vec<f64> = Vec::with_capacity(64);

    for poly in polys {
        // Latitude extent of this polygon -> row range.
        let (mut min_lat, mut max_lat) = (f64::MAX, f64::MIN);
        for p in poly.iter().flatten() {
            min_lat = min_lat.min(p[1]);
            max_lat = max_lat.max(p[1]);
        }
        let row0 = (((90.0 - max_lat) / 180.0 * h as f64).floor() as isize).max(0) as usize;
        let row1 = (((90.0 - min_lat) / 180.0 * h as f64).ceil() as usize).min(h);

        for row in row0..row1 {
            for s in 0..SAMPLES {
                let y = row as f64 + (s as f64 + 0.5) / SAMPLES as f64;
                let lat = 90.0 - y / h as f64 * 180.0;
                xs.clear();
                for ring in poly {
                    let n = ring.len();
                    for i in 0..n {
                        let a = ring[i];
                        let b = ring[(i + 1) % n];
                        if (a[1] > lat) != (b[1] > lat) {
                            let t = (lat - a[1]) / (b[1] - a[1]);
                            xs.push(a[0] + t * (b[0] - a[0]));
                        }
                    }
                }
                xs.sort_by(|a, b| a.total_cmp(b));
                for pair in xs.as_chunks::<2>().0 {
                    let c0 = ((pair[0] + 180.0) / 360.0 * w as f64).round().max(0.0) as usize;
                    let c1 = (((pair[1] + 180.0) / 360.0 * w as f64).round() as usize).min(w);
                    for c in &mut cover[row * w + c0.min(w)..row * w + c1] {
                        *c = c.saturating_add(1);
                    }
                }
            }
        }
    }

    let mut rgba = Vec::with_capacity(w * h * 4);
    for row in 0..h {
        let lat = 90.0 - (row as f32 + 0.5) / h as f32 * 180.0;
        let land = if lat.abs() > 60.0 { ICE_RGBA } else { LAND_RGBA };
        for col in 0..w {
            let k = cover[row * w + col].min(SAMPLES) as f32 / SAMPLES as f32;
            for i in 0..4 {
                let v = OCEAN_RGBA[i] as f32 * (1.0 - k) + land[i] as f32 * k;
                rgba.push(v.round() as u8);
            }
        }
    }
    LandTexture { width, height, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_rasterizes() {
        let polys = land_polygons().unwrap();
        assert!(polys.len() > 100);
        let tex = rasterize(&polys, 360, 180);
        let px = |lat: f32, lon: f32| {
            let r = ((90.0 - lat) / 180.0 * 180.0) as usize;
            let c = ((lon + 180.0) / 360.0 * 360.0) as usize;
            let i = (r * 360 + c) * 4;
            [tex.rgba[i], tex.rgba[i + 1], tex.rgba[i + 2]]
        };
        let ocean = [OCEAN_RGBA[0], OCEAN_RGBA[1], OCEAN_RGBA[2]];
        // Central Africa is land, mid-Pacific is ocean.
        assert_ne!(px(5.0, 20.0), ocean);
        assert_eq!(px(0.0, -150.0), ocean);
        // Antarctica interior.
        assert_ne!(px(-85.0, 0.0), ocean);
    }
}
