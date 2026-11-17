//! Shared helpers for downloading data: HTTP GET with limits, disk cache directory, and a
//! background fetcher that runs a job in a thread and re-runs it periodically (native only).

use anyhow::{bail, Context, Result};
use std::io::Read;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use web_time::{Duration, Instant};

const MAX_DOWNLOAD_BYTES: u64 = 32 * 1024 * 1024;

/// HTTP GET into memory (gzip accepted), with a global timeout and a size limit.
pub fn http_get(url: &str) -> Result<Vec<u8>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(120)))
        .user_agent("earth-viz (open-source weather visualization)")
        .build()
        .into();
    let mut resp = agent.get(url).call().context("HTTP request")?;
    let mut bytes = Vec::new();
    resp.body_mut()
        .as_reader()
        .take(MAX_DOWNLOAD_BYTES)
        .read_to_end(&mut bytes)
        .context("reading body")?;
    if bytes.is_empty() {
        bail!("empty response");
    }
    Ok(bytes)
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

/// Remove files in the cache dir whose name starts with `prefix`, except `keep`.
pub fn prune_cache(prefix: &str, keep: &std::path::Path) {
    if let Ok(entries) = std::fs::read_dir(cache_dir()) {
        for e in entries.flatten() {
            let p = e.path();
            let ours = p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(prefix));
            if ours && p != keep {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

pub fn now_unix() -> i64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

type Job<T> = Arc<dyn Fn() -> Result<T> + Send + Sync>;

/// Runs `job` in a background thread now and then every `refresh`; retries sooner on failure.
pub struct Fetcher<T: Send + 'static> {
    job: Job<T>,
    rx: Option<Receiver<Result<T, String>>>,
    next_run: Instant,
    refresh: Duration,
    retry: Duration,
    error: Option<String>,
    has_data: bool,
}

impl<T: Send + 'static> Fetcher<T> {
    pub fn new(job: impl Fn() -> Result<T> + Send + Sync + 'static, refresh: Duration) -> Self {
        let mut f = Self {
            job: Arc::new(job),
            rx: None,
            next_run: Instant::now(),
            refresh,
            retry: Duration::from_secs(5 * 60),
            error: None,
            has_data: false,
        };
        f.start();
        f
    }

    fn start(&mut self) {
        let (tx, rx) = channel();
        let job = self.job.clone();
        let spawned = std::thread::Builder::new()
            .name("data-fetch".into())
            .spawn(move || {
                let _ = tx.send(job().map_err(|e| format!("{e:#}")));
            });
        if spawned.is_ok() {
            self.rx = Some(rx);
        }
    }

    /// Call every frame. Returns a new result when one has arrived.
    pub fn poll(&mut self) -> Option<T> {
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(Ok(v)) => {
                    self.rx = None;
                    self.error = None;
                    self.has_data = true;
                    self.next_run = Instant::now() + self.refresh;
                    return Some(v);
                }
                Ok(Err(e)) => {
                    log::warn!("fetch failed: {e}");
                    self.rx = None;
                    self.error = Some(e);
                    self.next_run = Instant::now() + self.retry;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.rx = None;
                    self.next_run = Instant::now() + self.retry;
                }
            }
        } else if Instant::now() >= self.next_run {
            self.start();
        }
        None
    }

    pub fn is_loading(&self) -> bool {
        self.rx.is_some()
    }

    /// Last error, if the most recent attempt failed.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn has_data(&self) -> bool {
        self.has_data
    }

    /// Short status for the UI.
    pub fn status(&self, ready: &str) -> String {
        match (self.has_data, self.is_loading(), self.error()) {
            (false, true, _) => "loading…".into(),
            (false, false, Some(e)) => format!("unavailable: {}", e.chars().take(70).collect::<String>()),
            (false, false, None) => "waiting".into(),
            (true, true, _) => format!("{ready} (checking for update)"),
            (true, false, _) => ready.to_string(),
        }
    }
}
