//! Ocean surface currents: geostrophic velocity (ugos/vgos) from satellite altimetry,
//! NOAA CoastWatch ERDDAP dataset `nesdisSSH1day` (0.25°, daily; requested with stride 4,
//! i.e. ~1°). No registration needed. The dataset lags real time by several weeks.
//! Native only.
//!
//! Data: NOAA CoastWatch / NESDIS, public domain (US government work).

use super::fetch::{cache_dir, http_get};
use crate::layers::wind::WindField;
use anyhow::{bail, Context, Result};

const DATASET_URL: &str = "https://coastwatch.pfeg.noaa.gov/erddap/griddap/nesdisSSH1day.csv0";
/// Re-download at most this often (the dataset updates daily).
const CACHE_MAX_AGE_SECS: u64 = 12 * 3600;

pub struct CurrentData {
    /// Currents in m/s on the same 1° grid as wind; NaN over land.
    pub field: WindField,
    /// "YYYY-MM-DD" of the data.
    pub date: String,
}

fn url(var: &str) -> String {
    // var[(last)][lat: -89.875..89.875 step 4][lon: -179.875..179.875 step 4], brackets encoded.
    format!(
        "{DATASET_URL}?{var}%5B(last)%5D%5B(-89.875):4:(89.875)%5D%5B(-179.875):4:(179.875)%5D"
    )
}

fn cached_or_download(var: &str) -> Result<String> {
    let path = cache_dir().join(format!("currents_{var}.csv"));
    let fresh = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age.as_secs() < CACHE_MAX_AGE_SECS);
    if fresh {
        return std::fs::read_to_string(&path).context("reading cache");
    }
    let bytes = http_get(&url(var)).with_context(|| format!("downloading {var}"))?;
    let text = String::from_utf8(bytes).context("not UTF-8")?;
    if text.starts_with("Error") {
        bail!("ERDDAP: {}", text.lines().nth(2).unwrap_or("error").trim());
    }
    std::fs::create_dir_all(cache_dir())?;
    std::fs::write(&path, &text)?;
    log::info!("currents: downloaded {var} ({} bytes)", text.len());
    Ok(text)
}

pub fn fetch() -> Result<CurrentData> {
    // The server is slow (~10 s per component even gzipped): fetch both in parallel.
    let v_job = std::thread::spawn(|| cached_or_download("vgos"));
    let u = cached_or_download("ugos")?;
    let v = v_job
        .join()
        .map_err(|_| anyhow::anyhow!("download thread panicked"))??;
    let mut field = WindField::new(360, 181);
    field.u.iter_mut().for_each(|x| *x = f32::NAN);
    field.v.iter_mut().for_each(|x| *x = f32::NAN);
    let date = parse_into(&u, &mut field.u)?;
    parse_into(&v, &mut field.v)?;
    Ok(CurrentData { field, date })
}

/// Parse ERDDAP `.csv0` lines "time,lat,lon,value" into a 360×181 grid. Returns the date.
pub fn parse_into(text: &str, grid: &mut [f32]) -> Result<String> {
    let mut date = String::new();
    let mut n = 0usize;
    for line in text.lines() {
        let mut it = line.split(',');
        let (Some(t), Some(lat), Some(lon), Some(val)) = (it.next(), it.next(), it.next(), it.next())
        else {
            continue;
        };
        let (Ok(lat), Ok(lon)) = (lat.parse::<f32>(), lon.parse::<f32>()) else { continue };
        if date.is_empty() {
            date = t.get(0..10).unwrap_or(t).to_string();
        }
        let Ok(val) = val.parse::<f32>() else { continue }; // "NaN" parses, junk doesn't
        let row = (90.0 - lat).round();
        let col = ((lon + 180.0).rem_euclid(360.0)).round() as usize % 360;
        if (0.0..181.0).contains(&row) {
            grid[row as usize * 360 + col] = val;
            n += 1;
        }
    }
    if n < 10_000 {
        bail!("unexpected currents response ({n} values)");
    }
    Ok(date)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_csv0() {
        let mut text = String::new();
        for i in 0..20_000 {
            let lat = -89.875 + (i / 360) as f32;
            let lon = -179.875 + (i % 360) as f32;
            let val = if i == 0 { "NaN".to_string() } else { "0.5".to_string() };
            text.push_str(&format!("2026-09-28T00:00:00Z,{lat},{lon},{val}\n"));
        }
        let mut grid = vec![f32::NAN; 360 * 181];
        let date = parse_into(&text, &mut grid).unwrap();
        assert_eq!(date, "2026-09-28");
        // lat -89.875 -> row 180; lon -178.875 -> col 1.
        assert_eq!(grid[180 * 360 + 1], 0.5);
        assert!(grid[180 * 360].is_nan());
    }
}
