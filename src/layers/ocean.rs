//! Ocean layer state: waves (NOAA GFS-Wave) and surface currents (NOAA CoastWatch),
//! fetched in the background. In the browser build these sources are not wired up yet.

use crate::data::grid::ScalarGrid;
use crate::layers::wind::WindField;

#[cfg(not(target_arch = "wasm32"))]
use crate::data::{currents, fetch::Fetcher, waves};
#[cfg(not(target_arch = "wasm32"))]
use web_time::Duration;

pub struct Waves {
    pub height: ScalarGrid,
    pub direction: ScalarGrid,
    pub period: ScalarGrid,
    pub label: String,
}

pub struct Currents {
    pub field: WindField,
    pub date: String,
}

pub struct OceanLayer {
    pub waves: Option<Waves>,
    pub currents: Option<Currents>,
    /// Incremented when new wave data arrives (the renderer re-uploads its texture).
    pub waves_version: u64,
    #[cfg(not(target_arch = "wasm32"))]
    waves_fetch: Option<Fetcher<waves::WaveData>>,
    #[cfg(not(target_arch = "wasm32"))]
    currents_fetch: Option<Fetcher<currents::CurrentData>>,
}

impl OceanLayer {
    /// `online = false` never touches the network.
    pub fn new(online: bool) -> Self {
        #[cfg(target_arch = "wasm32")]
        let _ = online;
        Self {
            waves: None,
            currents: None,
            waves_version: 0,
            #[cfg(not(target_arch = "wasm32"))]
            waves_fetch: online.then(|| {
                Fetcher::new(
                    || waves::fetch_latest(crate::data::fetch::now_unix()),
                    Duration::from_secs(30 * 60),
                )
            }),
            #[cfg(not(target_arch = "wasm32"))]
            currents_fetch: online.then(|| Fetcher::new(currents::fetch, Duration::from_secs(6 * 3600))),
        }
    }

    pub fn update(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(w) = self.waves_fetch.as_mut().and_then(|f| f.poll()) {
                log::info!("waves: GFS-Wave {} loaded", w.cycle.label());
                self.waves = Some(Waves {
                    height: w.height,
                    direction: w.direction,
                    period: w.period,
                    label: format!("NOAA GFS-Wave {} analysis", w.cycle.label()),
                });
                self.waves_version += 1;
            }
            if let Some(c) = self.currents_fetch.as_mut().and_then(|f| f.poll()) {
                log::info!("currents: data for {} loaded", c.date);
                self.currents = Some(Currents {
                    field: c.field,
                    date: c.date,
                });
            }
        }
    }

    pub fn waves_status(&self) -> String {
        let ready = self.waves.as_ref().map(|w| w.label.clone()).unwrap_or_default();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(f) = &self.waves_fetch {
            return f.status(&ready);
        }
        if ready.is_empty() { "offline".into() } else { ready }
    }

    pub fn currents_status(&self) -> String {
        let ready = self
            .currents
            .as_ref()
            .map(|c| format!("NOAA CoastWatch geostrophic currents, {}", c.date))
            .unwrap_or_default();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(f) = &self.currents_fetch {
            return f.status(&ready);
        }
        if ready.is_empty() { "offline".into() } else { ready }
    }
}
