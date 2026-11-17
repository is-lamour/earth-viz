//! Real wind from NOAA GFS (native only). Downloads in a background thread so the UI never
//! blocks; shows the synthetic field until the first real field arrives, and on failure.

use super::{synthetic::SyntheticWind, WindField, WindSource};
use crate::data::gfs;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use web_time::{Duration, Instant};

/// How often to look for a newer GFS cycle (new cycles appear every 6 h).
const REFRESH_EVERY: Duration = Duration::from_secs(30 * 60);
/// Wait before retrying after a failed download.
const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);

enum State {
    Loading,
    Ready(gfs::Cycle),
    Failed(String),
}

pub struct GfsWind {
    fallback: SyntheticWind,
    field: Option<WindField>,
    state: State,
    pending: Option<Receiver<Result<(WindField, gfs::Cycle), String>>>,
    next_check: Instant,
    name: String,
}

impl GfsWind {
    pub fn new(fallback: SyntheticWind) -> Self {
        let mut s = Self {
            fallback,
            field: None,
            state: State::Loading,
            pending: None,
            next_check: Instant::now(),
            name: String::new(),
        };
        s.start_fetch();
        s.update_name();
        s
    }

    fn start_fetch(&mut self) {
        let (tx, rx) = channel();
        let now = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        std::thread::Builder::new()
            .name("gfs-fetch".into())
            .spawn(move || {
                let r = gfs::fetch_latest(now, &gfs::cache_dir()).map_err(|e| format!("{e:#}"));
                let _ = tx.send(r);
            })
            .ok();
        self.pending = Some(rx);
    }

    fn update_name(&mut self) {
        self.name = match &self.state {
            State::Loading if self.field.is_some() => "NOAA GFS (checking for update)".into(),
            State::Loading => "NOAA GFS: loading… (synthetic meanwhile)".into(),
            State::Ready(c) => format!("NOAA GFS {} analysis", c.label()),
            State::Failed(e) => format!("NOAA GFS unavailable ({e}); synthetic"),
        };
    }
}

impl WindSource for GfsWind {
    fn name(&self) -> &str {
        &self.name
    }

    fn update(&mut self, unix: f64) {
        self.fallback.update(unix);
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Ok((field, cycle))) => {
                    log::info!("wind: NOAA GFS {} loaded", cycle.label());
                    self.field = Some(field);
                    self.state = State::Ready(cycle);
                    self.pending = None;
                    self.next_check = Instant::now() + REFRESH_EVERY;
                }
                Ok(Err(e)) => {
                    log::warn!("wind: GFS fetch failed: {e}");
                    // Keep showing an older real field if we have one.
                    let short: String = e.chars().take(60).collect();
                    self.state = match (&self.field, &self.state) {
                        (Some(_), State::Ready(c)) => State::Ready(*c),
                        _ => State::Failed(short),
                    };
                    self.pending = None;
                    self.next_check = Instant::now() + RETRY_AFTER;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.next_check = Instant::now() + RETRY_AFTER;
                }
            }
            self.update_name();
        } else if Instant::now() >= self.next_check {
            self.start_fetch();
            if self.field.is_none() {
                self.state = State::Loading;
            }
            self.update_name();
        }
    }

    fn field(&self) -> &WindField {
        self.field.as_ref().unwrap_or_else(|| self.fallback.field())
    }
}
