//! NASA GISTEMP v4 surface temperature anomalies (vs 1951–1980), 2° grid, monthly since 1880.
//! Fetched per year through the NOAA PSL OPeNDAP mirror (data.giss.nasa.gov itself may be
//! unreachable), averaged to an annual mean and cached on disk. Native only.
//!
//! Data: NASA GISS Surface Temperature Analysis (GISTEMP v4), 1200 km smoothing, land+ocean;
//! distributed by NOAA PSL. Public domain (US government work).

use super::fetch::{cache_dir, http_get};
use anyhow::{bail, Context, Result};

const BASE_URL: &str =
    "https://psl.noaa.gov/thredds/dodsC/Datasets/gistemp/combined/1200km/air.2x2.1200.mon.anom.comb.nc";
pub const FIRST_YEAR: i32 = 1880;
pub const COLS: usize = 180;
pub const ROWS: usize = 90;

/// Annual mean anomaly. Cell (r, c) is centered at lat 89 - 2r, lon -179 + 2c. NaN = no data.
#[derive(Clone)]
pub struct ClimateGrid {
    pub year: i32,
    /// Months averaged (12, or fewer for the current year).
    pub months: usize,
    /// Total months available in the dataset (to know the last year).
    pub months_total: usize,
    pub values: Vec<f32>,
}

impl ClimateGrid {
    /// Area-weighted global mean of the valid cells, °C.
    pub fn global_mean(&self) -> Option<f32> {
        let (mut sum, mut wsum) = (0.0f64, 0.0f64);
        for r in 0..ROWS {
            let w = (89.0 - 2.0 * r as f64).to_radians().cos();
            for c in 0..COLS {
                let v = self.values[r * COLS + c];
                if v.is_finite() {
                    sum += v as f64 * w;
                    wsum += w;
                }
            }
        }
        (wsum > 0.0).then(|| (sum / wsum) as f32)
    }

    /// Value at a point (nearest cell).
    pub fn sample(&self, lat: f32, lon: f32) -> f32 {
        let r = (((90.0 - lat) / 2.0).floor() as usize).min(ROWS - 1);
        let c = ((((lon + 180.0).rem_euclid(360.0)) / 2.0).floor() as usize).min(COLS - 1);
        self.values[r * COLS + c]
    }
}

/// Number of months in the dataset (from the OPeNDAP DDS).
pub fn available_months() -> Result<usize> {
    let dds = String::from_utf8(http_get(&format!("{BASE_URL}.dds"))?)?;
    let i = dds.find("time = ").context("no time dimension in DDS")?;
    let digits: String = dds[i + 7..].chars().take_while(|c| c.is_ascii_digit()).collect();
    Ok(digits.parse()?)
}

pub fn last_year(months_total: usize) -> i32 {
    FIRST_YEAR + (months_total as i32 - 1) / 12
}

/// Annual mean for `year` (cached on disk; the cache name includes the month count so the
/// still-running current year is refreshed when new months appear).
pub fn annual(year: i32, months_total: usize) -> Result<ClimateGrid> {
    let first = ((year - FIRST_YEAR) * 12) as usize;
    if year < FIRST_YEAR || first >= months_total {
        bail!("year {year} not in dataset");
    }
    let months = (months_total - first).min(12);
    let path = cache_dir().join(format!("gistemp_{year}_m{months}.bin"));
    if let Ok(bytes) = std::fs::read(&path) {
        if bytes.len() == ROWS * COLS * 4 {
            let values = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
            return Ok(ClimateGrid { year, months, months_total, values });
        }
    }

    let url = format!(
        "{BASE_URL}.dods?air.air%5B{}:1:{}%5D%5B0:1:{}%5D%5B0:1:{}%5D",
        first,
        first + months - 1,
        ROWS - 1,
        COLS - 1
    );
    let raw = parse_dods_f32(&http_get(&url).with_context(|| format!("downloading {year}"))?)?;
    if raw.len() != months * ROWS * COLS {
        bail!("unexpected size {} for {months} months", raw.len());
    }
    let values = annual_mean(&raw, months);

    std::fs::create_dir_all(cache_dir())?;
    // Drop older partial versions of this year.
    super::fetch::prune_cache(&format!("gistemp_{year}_m"), &path);
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write(&path, bytes)?;
    log::info!("climate: GISTEMP {year} downloaded ({months} months)");
    Ok(ClimateGrid { year, months, months_total, values })
}

/// Mean over months per cell in the source layout (lat 89..-89, lon 1..359), converted to
/// our layout (lon -179..179). Needs at least half of the months; missing = NaN.
fn annual_mean(raw: &[f32], months: usize) -> Vec<f32> {
    let n = ROWS * COLS;
    let mut out = vec![f32::NAN; n];
    for r in 0..ROWS {
        for c_src in 0..COLS {
            let (mut sum, mut count) = (0.0f32, 0usize);
            for m in 0..months {
                let v = raw[m * n + r * COLS + c_src];
                if v.abs() < 100.0 {
                    // missing_value is 9999
                    sum += v;
                    count += 1;
                }
            }
            if count * 2 >= months {
                // Source lon = 1 + 2*c_src (0..360); ours starts at -179.
                let lon = 1.0 + 2.0 * c_src as f32;
                let c = (((lon + 180.0).rem_euclid(360.0)) / 2.0).floor() as usize % COLS;
                out[r * COLS + c] = sum / count as f32;
            }
        }
    }
    out
}

/// Parse an OPeNDAP `.dods` response holding a single Float32 array:
/// text DDS, "Data:\n", then two big-endian u32 counts and big-endian f32 values.
pub fn parse_dods_f32(bytes: &[u8]) -> Result<Vec<f32>> {
    let marker = b"\nData:\n";
    let pos = bytes
        .windows(marker.len())
        .position(|w| w == marker)
        .context("no Data: marker in DODS response")?
        + marker.len();
    let body = &bytes[pos..];
    if body.len() < 8 {
        bail!("truncated DODS response");
    }
    let n = u32::from_be_bytes([body[0], body[1], body[2], body[3]]) as usize;
    let vals = &body[8..];
    if vals.len() < n * 4 {
        bail!("truncated DODS data: {} of {} values", vals.len() / 4, n);
    }
    Ok(vals[..n * 4].as_chunks::<4>().0.iter().map(|b| f32::from_be_bytes(*b)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dods_and_averages() {
        // Two months, all cells: month 0 = 1.0, month 1 = 3.0, one cell missing in both.
        let n = ROWS * COLS;
        let mut vals = vec![1.0f32; n];
        vals.extend(std::iter::repeat_n(3.0f32, n));
        vals[5] = 9999.0;
        vals[n + 5] = 9999.0;
        let mut bytes = b"Dataset {\n  Float32 air[time = 2][lat = 90][lon = 180];\n} x;\nData:\n".to_vec();
        bytes.extend_from_slice(&((2 * n) as u32).to_be_bytes());
        bytes.extend_from_slice(&((2 * n) as u32).to_be_bytes());
        for v in &vals {
            bytes.extend_from_slice(&v.to_be_bytes());
        }
        let raw = parse_dods_f32(&bytes).unwrap();
        assert_eq!(raw.len(), 2 * n);
        let mean = annual_mean(&raw, 2);
        // Source column 0 is lon 1° -> our column 90; source column 5 is lon 11° -> column 95.
        assert_eq!(mean[90], 2.0);
        assert!(mean[95].is_nan());
        let g = ClimateGrid { year: 2000, months: 2, months_total: 24, values: mean };
        assert!((g.global_mean().unwrap() - 2.0).abs() < 1e-4);
        assert_eq!(g.sample(89.5, 1.5), 2.0);
        assert_eq!(last_year(1762), 2026);
    }
}
