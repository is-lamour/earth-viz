//! NOAA GFS-Wave (WAVEWATCH III) analysis: significant wave height, peak direction and
//! period. Downloaded through the NOMADS GRIB filter (global 0.25° file, ~1.8 MB with three
//! JPEG2000-packed fields), binned to a 0.5° grid, cached on disk per model cycle. Native only.
//!
//! Data: NOAA/NCEP, public domain (US government work).

use super::fetch::{cache_dir, http_get, prune_cache};
use super::gfs::Cycle;
use super::grid::{Binner, ScalarGrid};
use anyhow::{bail, Context, Result};
use grib::LatLons;

pub const GRID_W: usize = 720;
pub const GRID_H: usize = 361;
const CACHE_PREFIX: &str = "gfswave_";

pub struct WaveData {
    /// Significant height of combined wind waves and swell, m.
    pub height: ScalarGrid,
    /// Primary wave direction, degrees the waves come FROM.
    pub direction: ScalarGrid,
    /// Primary wave mean period, s.
    pub period: ScalarGrid,
    pub cycle: Cycle,
}

fn url(c: Cycle) -> String {
    let (d, h) = c.date_hour();
    format!(
        "https://nomads.ncep.noaa.gov/cgi-bin/filter_gfswave.pl?dir=%2Fgfs.{d}%2F{h}%2Fwave%2Fgridded\
         &file=gfswave.t{h}z.global.0p25.f000.grib2&var_HTSGW=on&var_DIRPW=on&var_PERPW=on"
    )
}

/// Newest available cycle, from cache or network.
pub fn fetch_latest(now_unix: i64) -> Result<WaveData> {
    let dir = cache_dir();
    std::fs::create_dir_all(&dir)?;
    let mut last_err = None;
    for cycle in Cycle::candidates(now_unix, 4) {
        let (d, h) = cycle.date_hour();
        let path = dir.join(format!("{CACHE_PREFIX}{d}_{h}z.grb2"));
        let bytes = if path.exists() {
            std::fs::read(&path)?
        } else {
            match http_get(&url(cycle)).and_then(|b| {
                if b.starts_with(b"GRIB") {
                    Ok(b)
                } else {
                    bail!("not a GRIB file")
                }
            }) {
                Ok(b) => {
                    std::fs::write(&path, &b)?;
                    log::info!("GFS-Wave {}: downloaded {} bytes", cycle.label(), b.len());
                    b
                }
                Err(e) => {
                    log::info!("GFS-Wave {} not available: {e:#}", cycle.label());
                    last_err = Some(e);
                    continue;
                }
            }
        };
        match decode(&bytes, cycle) {
            Ok(w) => {
                prune_cache(CACHE_PREFIX, &path);
                return Ok(w);
            }
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                last_err = Some(e);
            }
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("no GFS-Wave cycle available")))
}

pub fn decode(bytes: &[u8], cycle: Cycle) -> Result<WaveData> {
    let grib2 = grib::from_bytes(bytes).context("parsing GRIB2")?;
    let (mut height, mut direction, mut period) = (None, None, None);
    for (_idx, sub) in grib2.iter() {
        let discipline = sub.indicator().discipline;
        let cat = sub.prod_def().parameter_category();
        let num = sub.prod_def().parameter_number();
        // Discipline 10 (oceanographic), category 0 (waves).
        let which = match (discipline, cat, num) {
            (10, Some(0), Some(3)) => 0,  // HTSGW
            (10, Some(0), Some(10)) => 1, // DIRPW
            (10, Some(0), Some(11)) => 2, // PERPW
            _ => continue,
        };
        let mut bin = Binner::new(GRID_W, GRID_H, which == 1);
        let latlons = sub.latlons().context("grid coordinates")?;
        let decoder = grib::Grib2SubmessageDecoder::from(sub).context("decoder")?;
        for ((lat, lon), v) in latlons.zip(decoder.dispatch().context("decoding")?) {
            bin.add(lat, lon, v);
        }
        let g = bin.finish();
        match which {
            0 => height = Some(g),
            1 => direction = Some(g),
            _ => period = Some(g),
        }
    }
    let height = height.context("HTSGW not found")?;
    let n = height.values.iter().filter(|v| v.is_finite()).count();
    if n < GRID_W * GRID_H / 3 {
        bail!("too few ocean points ({n})");
    }
    Ok(WaveData {
        direction: direction.unwrap_or_else(|| ScalarGrid::new(GRID_W, GRID_H)),
        period: period.unwrap_or_else(|| ScalarGrid::new(GRID_W, GRID_H)),
        height,
        cycle,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decodes a real file when `WAVE_SAMPLE` points to one (not run by default).
    #[test]
    #[ignore]
    fn decodes_real_sample() {
        let path = std::env::var("WAVE_SAMPLE").expect("set WAVE_SAMPLE");
        let w = decode(&std::fs::read(path).unwrap(), Cycle { unix: 0 }).unwrap();
        let max = w.height.values.iter().copied().filter(|v| v.is_finite()).fold(0.0, f32::max);
        assert!(max > 3.0 && max < 25.0, "max wave height {max}");
        // Land (central Africa) is missing, open Pacific is present.
        assert!(w.height.sample_nearest(5.0, 20.0).is_nan());
        assert!(w.height.sample_nearest(-30.0, -140.0).is_finite());
    }
}
