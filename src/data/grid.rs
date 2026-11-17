//! A scalar lat/lon grid (e.g. wave height) and resampling of scattered grid points into it.

/// Regular grid; row 0 = lat +90, last row = lat -90; column 0 = lon -180, spacing 360/width.
/// Missing values (land) are NaN.
#[derive(Clone)]
pub struct ScalarGrid {
    pub width: usize,
    pub height: usize,
    pub values: Vec<f32>,
}

impl ScalarGrid {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            values: vec![f32::NAN; width * height],
        }
    }

    pub fn cell_of(&self, lat: f64, lon: f64) -> Option<usize> {
        let row = ((90.0 - lat) / 180.0 * (self.height - 1) as f64).round();
        let col = ((lon + 180.0).rem_euclid(360.0) / 360.0 * self.width as f64).round() as usize % self.width;
        (0.0..self.height as f64)
            .contains(&row)
            .then(|| row as usize * self.width + col)
    }

    /// Nearest-cell value at a point (NaN if missing).
    pub fn sample_nearest(&self, lat: f32, lon: f32) -> f32 {
        self.cell_of(lat as f64, lon as f64)
            .map(|i| self.values[i])
            .unwrap_or(f32::NAN)
    }
}

/// Accumulates scattered (lat, lon, value) samples into grid cells (mean per cell).
/// `circular` averages angles in degrees correctly (e.g. wave direction).
pub struct Binner {
    grid: ScalarGrid,
    sum: Vec<f64>,
    sum2: Vec<f64>,
    count: Vec<u32>,
    circular: bool,
}

impl Binner {
    pub fn new(width: usize, height: usize, circular: bool) -> Self {
        Self {
            grid: ScalarGrid::new(width, height),
            sum: vec![0.0; width * height],
            sum2: vec![0.0; width * height],
            count: vec![0; width * height],
            circular,
        }
    }

    pub fn add(&mut self, lat: f64, lon: f64, v: f32) {
        if !v.is_finite() {
            return;
        }
        if let Some(i) = self.grid.cell_of(lat, lon) {
            if self.circular {
                let a = (v as f64).to_radians();
                self.sum[i] += a.sin();
                self.sum2[i] += a.cos();
            } else {
                self.sum[i] += v as f64;
            }
            self.count[i] += 1;
        }
    }

    pub fn finish(mut self) -> ScalarGrid {
        for i in 0..self.count.len() {
            if self.count[i] > 0 {
                self.grid.values[i] = if self.circular {
                    self.sum[i].atan2(self.sum2[i]).to_degrees().rem_euclid(360.0) as f32
                } else {
                    (self.sum[i] / self.count[i] as f64) as f32
                };
            }
        }
        self.grid
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binning_means_and_circular_mean() {
        let mut b = Binner::new(4, 3, false);
        b.add(0.0, 0.0, 1.0);
        b.add(0.1, 0.1, 3.0);
        b.add(10.0, 90.0, f32::NAN);
        let g = b.finish();
        assert_eq!(g.sample_nearest(0.0, 0.0), 2.0);
        assert!(g.sample_nearest(0.0, 90.0).is_nan());

        let mut c = Binner::new(4, 3, true);
        c.add(0.0, 0.0, 350.0);
        c.add(0.0, 0.0, 10.0);
        let d = c.finish().sample_nearest(0.0, 0.0);
        assert!(d < 0.01 || d > 359.99, "{d}");
    }
}
