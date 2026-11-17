//! NOAA GFS 10 m wind: download (NOMADS GRIB filter, 1°, ~150 KB), disk cache, GRIB2 decode.
//! Native only; the browser build will need a different fetch path.
//!
//! Data: NOAA/NCEP Global Forecast System, public domain (US government work).

use crate::layers::wind::WindField;
use anyhow::{bail, Context, Result};
use grib::LatLons;
use std::io::Read;
use std::path::{Path, PathBuf};

/// GFS runs every 6 h; the 1° analysis is usually published 3.5–5 h after the cycle time.
const PUBLISH_DELAY_HOURS: i64 = 4;
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cycle {
    /// Cycle start, UNIX seconds (a multiple of 6 h).
    pub unix: i64,
}

impl Cycle {
    /// Most recent cycles that should already be published, newest first.
    pub fn candidates(now_unix: i64, count: usize) -> Vec<Cycle> {
        let six = 6 * 3600;
        let latest = (now_unix - PUBLISH_DELAY_HOURS * 3600).div_euclid(six) * six;
        (0..count as i64).map(|i| Cycle { unix: latest - i * six }).collect()
    }

    /// ("YYYYMMDD", "HH").
    pub fn date_hour(self) -> (String, String) {
        let s = crate::sim::format_utc(self.unix as f64); // "YYYY-MM-DD HH:MM UTC"
        (s[0..10].replace('-', ""), s[11..13].to_string())
    }

    pub fn label(self) -> String {
        let (d, h) = self.date_hour();
        format!("{}-{}-{} {h}z", &d[0..4], &d[4..6], &d[6..8])
    }

    pub fn url(self) -> String {
        let (d, h) = self.date_hour();
        format!(
            "https://nomads.ncep.noaa.gov/cgi-bin/filter_gfs_1p00.pl?dir=%2Fgfs.{d}%2F{h}%2Fatmos\
             &file=gfs.t{h}z.pgrb2.1p00.f000&var_UGRD=on&var_VGRD=on&lev_10_m_above_ground=on"
        )
    }

    fn cache_file(self, dir: &Path) -> PathBuf {
        let (d, h) = self.date_hour();
        dir.join(format!("gfs_wind10m_{d}_{h}z.grb2"))
    }
}

/// `%LOCALAPPDATA%\earth-viz\cache` on Windows, `$XDG_CACHE_HOME`/`~/.cache` elsewhere,
/// `./cache` as a last resort.
pub fn cache_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CACHE_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")));
    match base {
        Some(b) => b.join("earth-viz").join("cache"),
        None => PathBuf::from("cache"),
    }
}

/// Get the newest available cycle: from the disk cache if present, otherwise download it.
/// Returns the decoded field and the cycle it belongs to.
pub fn fetch_latest(now_unix: i64, dir: &Path) -> Result<(WindField, Cycle)> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let mut last_err = None;
    for cycle in Cycle::candidates(now_unix, 4) {
        let path = cycle.cache_file(dir);
        let bytes = if path.exists() {
            log::info!("GFS {}: using cached {}", cycle.label(), path.display());
            std::fs::read(&path)?
        } else {
            match download(&cycle.url()) {
                Ok(b) => {
                    std::fs::write(&path, &b)?;
                    log::info!("GFS {}: downloaded {} bytes", cycle.label(), b.len());
                    b
                }
                Err(e) => {
                    log::info!("GFS {} not available: {e:#}", cycle.label());
                    last_err = Some(e);
                    continue;
                }
            }
        };
        match decode_wind(&bytes) {
            Ok(mut field) => {
                field.valid_time = cycle.unix as f64;
                prune_cache(dir, &path);
                return Ok((field, cycle));
            }
            Err(e) => {
                log::warn!("GFS {}: bad file, removing: {e:#}", cycle.label());
                let _ = std::fs::remove_file(&path);
                last_err = Some(e);
            }
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("no GFS cycle available")))
}

fn download(url: &str) -> Result<Vec<u8>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(60)))
        .user_agent("earth-viz (open-source weather visualization)")
        .build()
        .into();
    let mut resp = agent.get(url).call().context("HTTP request")?;
    let mut bytes = Vec::new();
    resp.body_mut()
        .as_reader()
        .take(MAX_FILE_BYTES)
        .read_to_end(&mut bytes)
        .context("reading body")?;
    if !bytes.starts_with(b"GRIB") {
        bail!("response is not a GRIB file ({} bytes)", bytes.len());
    }
    Ok(bytes)
}

/// Keep only the file in use (old cycles are not needed).
fn prune_cache(dir: &Path, keep: &Path) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            let is_ours = p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("gfs_wind10m_") && n.ends_with(".grb2"));
            if is_ours && p != keep {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

/// Decode UGRD/VGRD at 10 m from a GRIB2 file into a 1° WindField (lon -180..179, lat 90..-90).
pub fn decode_wind(bytes: &[u8]) -> Result<WindField> {
    let grib2 = grib::from_bytes(bytes).context("parsing GRIB2")?;
    let mut field = WindField::new(360, 181);
    let (mut got_u, mut got_v) = (false, false);
    for (_idx, sub) in grib2.iter() {
        let discipline = sub.indicator().discipline;
        let category = sub.prod_def().parameter_category();
        let number = sub.prod_def().parameter_number();
        // Discipline 0 (meteorology), category 2 (momentum): 2 = UGRD, 3 = VGRD.
        let target = match (discipline, category, number) {
            (0, Some(2), Some(2)) => &mut field.u,
            (0, Some(2), Some(3)) => &mut field.v,
            _ => continue,
        };
        let is_u = number == Some(2);
        let latlons = sub.latlons().context("grid coordinates")?;
        let decoder = grib::Grib2SubmessageDecoder::from(sub).context("decoder")?;
        let values = decoder.dispatch().context("decoding values")?;
        let mut n = 0usize;
        for ((lat, lon), value) in latlons.zip(values) {
            let row = (90.0 - lat).round();
            let col = ((lon + 180.0).rem_euclid(360.0)).round() % 360.0;
            if !(0.0..181.0).contains(&row) || !value.is_finite() {
                continue;
            }
            target[row as usize * 360 + col as usize] = value;
            n += 1;
        }
        if n < 360 * 181 {
            bail!("unexpected grid: only {n} points");
        }
        if is_u {
            got_u = true;
        } else {
            got_v = true;
        }
    }
    if !(got_u && got_v) {
        bail!("UGRD/VGRD at 10 m not found");
    }
    Ok(field)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycles_respect_publish_delay() {
        // 16:56 UTC minus the 4 h publish delay = 12:56, so the newest cycle is 12z.
        let now = 1_794_934_560; // 2026-11-17 16:56:00 UTC
        let c = Cycle::candidates(now, 3);
        assert_eq!(c[0].label(), "2026-11-17 12z");
        assert_eq!(c[1].label(), "2026-11-17 06z");
        assert_eq!(c[2].label(), "2026-11-17 00z");
        assert!(c[0].url().contains("gfs.20261117%2F12%2Fatmos&file=gfs.t12z.pgrb2.1p00.f000"));
    }

    /// Decodes a real file when `GFS_SAMPLE` points to one (not run by default).
    #[test]
    #[ignore]
    fn decodes_real_sample() {
        let path = std::env::var("GFS_SAMPLE").expect("set GFS_SAMPLE");
        let f = decode_wind(&std::fs::read(path).unwrap()).unwrap();
        let max = f.u.iter().zip(&f.v).map(|(u, v)| u.hypot(*v)).fold(0.0, f32::max);
        assert!(max > 10.0 && max < 80.0, "max {max}");
    }
}
