//! Climate layer: annual temperature anomaly for a selected year, loaded on demand.

#[cfg(not(target_arch = "wasm32"))]
pub use crate::data::climate::ClimateGrid;

#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// Until the dataset size is known, offer years up to this one.
const DEFAULT_LAST_YEAR: i32 = 2025;

pub struct ClimateLayer {
    #[cfg(not(target_arch = "wasm32"))]
    pub grid: Option<ClimateGrid>,
    /// Incremented when a new grid arrives (the renderer re-uploads its texture).
    pub version: u64,
    months_total: Option<usize>,
    error: Option<String>,
    online: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pending: Option<(i32, Receiver<Result<ClimateGrid, String>>)>,
    /// Year of the most recent request (to avoid retrying a failed year every frame).
    last_attempt: Option<i32>,
}

impl ClimateLayer {
    pub fn new(online: bool) -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            grid: None,
            version: 0,
            months_total: None,
            error: None,
            online,
            #[cfg(not(target_arch = "wasm32"))]
            pending: None,
            last_attempt: None,
        }
    }

    pub fn first_year(&self) -> i32 {
        1880
    }

    pub fn last_year(&self) -> i32 {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(m) = self.months_total {
            return crate::data::climate::last_year(m);
        }
        DEFAULT_LAST_YEAR
    }

    /// Call every frame while the layer is visible. Starts loading `year` when needed
    /// (one request at a time; the newest wish wins once the current one finishes).
    pub fn update(&mut self, year: i32) {
        #[cfg(target_arch = "wasm32")]
        let _ = year;
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some((_, rx)) = &self.pending {
                match rx.try_recv() {
                    Ok(Ok(g)) => {
                        self.months_total = Some(g.months_total);
                        self.grid = Some(g);
                        self.version += 1;
                        self.error = None;
                        self.pending = None;
                    }
                    Ok(Err(e)) => {
                        log::warn!("climate: {e}");
                        self.error = Some(e);
                        self.pending = None;
                    }
                    Err(TryRecvError::Empty) => return,
                    Err(TryRecvError::Disconnected) => self.pending = None,
                }
            }
            let have = self.grid.as_ref().map(|g| g.year);
            let failed_same = self.error.is_some() && self.last_attempt == Some(year);
            if self.online && have != Some(year) && self.pending.is_none() && !failed_same {
                let (tx, rx) = channel();
                let known = self.months_total;
                std::thread::Builder::new()
                    .name("climate-fetch".into())
                    .spawn(move || {
                        let r = (|| {
                            let total = match known {
                                Some(t) => t,
                                None => crate::data::climate::available_months()?,
                            };
                            crate::data::climate::annual(year, total)
                        })();
                        let _ = tx.send(r.map_err(|e| format!("{e:#}")));
                    })
                    .ok();
                self.pending = Some((year, rx));
                self.last_attempt = Some(year);
            }
        }
    }

    pub fn status(&self) -> String {
        if !self.online {
            return "offline".into();
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some((y, _)) = &self.pending {
                return format!("loading {y}…");
            }
            if let Some(e) = &self.error {
                return format!("unavailable: {}", e.chars().take(70).collect::<String>());
            }
            if let Some(g) = &self.grid {
                let months = if g.months < 12 {
                    format!(", first {} months", g.months)
                } else {
                    String::new()
                };
                return format!("NASA GISTEMP v4 (via NOAA PSL), {}{months}", g.year);
            }
        }
        "not loaded".into()
    }

    /// (global mean anomaly °C, value at a point) for the loaded year.
    pub fn readout(&self, lat: f32, lon: f32) -> Option<(i32, Option<f32>, f32)> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(g) = &self.grid {
            return Some((g.year, g.global_mean(), g.sample(lat, lon)));
        }
        #[cfg(target_arch = "wasm32")]
        let _ = (lat, lon);
        None
    }
}
