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
    /// Land coverage per pixel (0 = ocean, 255 = land), row 0 = north (lat +90),
    /// column 0 = lon -180. Colors are applied in the shader, which also thresholds the
    /// bilinearly filtered coverage at 0.5 so coastlines stay smooth when magnified.
    pub coverage: Vec<u8>,
}

/// Rasterize polygons into a coverage mask with an even-odd scanline fill (per polygon,
/// so holes work). Anti-aliased: 4 sub-scanlines per row, exact fractional coverage of
/// the span ends horizontally.
pub fn rasterize(polys: &[Polygon], width: u32, height: u32) -> LandTexture {
    let (w, h) = (width as usize, height as usize);
    const SAMPLES: usize = 4;
    let mut cover = vec![0f32; w * h];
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
            let line = &mut cover[row * w..(row + 1) * w];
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
                let weight = 1.0 / SAMPLES as f32;
                for pair in xs.as_chunks::<2>().0 {
                    // Span in pixel units, clamped to the texture.
                    let x0 = ((pair[0] + 180.0) / 360.0 * w as f64).clamp(0.0, w as f64);
                    let x1 = ((pair[1] + 180.0) / 360.0 * w as f64).clamp(0.0, w as f64);
                    add_span(line, x0 as f32, x1 as f32, weight);
                }
            }
        }
    }

    let coverage = cover
        .iter()
        .map(|&c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
        .collect();
    LandTexture {
        width,
        height,
        coverage,
    }
}

/// Add `weight` × (covered fraction) to each pixel of the span [x0, x1).
fn add_span(line: &mut [f32], x0: f32, x1: f32, weight: f32) {
    if x1 <= x0 {
        return;
    }
    let (c0, c1) = (x0.floor() as usize, x1.floor() as usize);
    if c0 == c1 {
        if let Some(px) = line.get_mut(c0) {
            *px += (x1 - x0) * weight;
        }
        return;
    }
    line[c0] += (c0 as f32 + 1.0 - x0) * weight;
    for px in &mut line[c0 + 1..c1] {
        *px += weight;
    }
    if let Some(px) = line.get_mut(c1) {
        *px += (x1 - c1 as f32) * weight;
    }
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
            let r = (90.0 - lat) as usize;
            let c = (lon + 180.0) as usize;
            tex.coverage[r * 360 + c]
        };
        // Central Africa is land, mid-Pacific is ocean, Antarctica interior is land.
        assert_eq!(px(5.0, 20.0), 255);
        assert_eq!(px(0.0, -150.0), 0);
        assert_eq!(px(-85.0, 0.0), 255);
    }

    #[test]
    fn span_coverage_is_fractional() {
        let mut line = vec![0.0; 4];
        add_span(&mut line, 0.5, 2.25, 1.0);
        assert_eq!(line, vec![0.5, 1.0, 0.25, 0.0]);
    }
}
