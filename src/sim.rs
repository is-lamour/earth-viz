//! Simulation clock with time acceleration, and UTC formatting without a date crate.

pub struct SimClock {
    /// Simulated UNIX time, seconds.
    pub unix: f64,
    /// Simulated seconds per real second (0 = paused).
    pub speed: f64,
}

impl SimClock {
    pub fn new(unix: f64) -> Self {
        Self { unix, speed: 1.0 }
    }

    /// Advance by `real_dt` seconds of wall time; returns the simulated time step.
    pub fn advance(&mut self, real_dt: f64) -> f64 {
        let dt = real_dt * self.speed;
        self.unix += dt;
        dt
    }
}

/// "YYYY-MM-DD HH:MM UTC" for a UNIX time.
pub fn format_utc(unix: f64) -> String {
    let secs = unix.floor() as i64;
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", sod / 3600, sod % 3600 / 60)
}

/// "2d 05h" / "7h 30m" for a duration in hours.
pub fn format_duration_hours(hours: f32) -> String {
    let total_min = (hours * 60.0).round().max(0.0) as i64;
    let (d, h, m) = (total_min / 1440, total_min % 1440 / 60, total_min % 60);
    if d > 0 {
        format!("{d}d {h:02}h")
    } else {
        format!("{h}h {m:02}m")
    }
}

/// Days since 1970-01-01 -> (year, month, day). Howard Hinnant's algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_dates() {
        assert_eq!(format_utc(0.0), "1970-01-01 00:00 UTC");
        assert_eq!(format_utc(951_782_400.0 + 3_661.0), "2000-02-29 01:01 UTC");
        assert_eq!(format_duration_hours(53.0), "2d 05h");
        assert_eq!(format_duration_hours(7.5), "7h 30m");
    }
}
