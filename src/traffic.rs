//! Daily download and upload totals, kept on this device only for the last 90 days.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf, time::Instant};

const KEEP_DAYS: i64 = 90;
const SHOWN_DAYS: i64 = 30;

/// What the interface shows. Days count from 1970-01-01 in local time.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub today: (u64, u64),
    pub month: (u64, u64),
    /// The last 30 days, oldest first, including days without traffic.
    pub days: Vec<(i64, u64, u64)>,
}

impl Summary {
    /// Whether a [`History`] computed this summary. A computed one lists every
    /// day it shows; the default lists none, and its zero totals are unknown
    /// rather than empty.
    pub fn is_computed(&self) -> bool {
        !self.days.is_empty()
    }
}

pub struct History {
    path: PathBuf,
    days: BTreeMap<i64, (u64, u64)>,
    saved: Instant,
    dirty: bool,
}

impl History {
    pub fn load(dir: &std::path::Path) -> Self {
        let path = dir.join("traffic.json");
        let days = std::fs::read(&path)
            .ok()
            .and_then(|data| serde_json::from_slice::<BTreeMap<i64, (u64, u64)>>(&data).ok())
            .unwrap_or_default();
        Self {
            path,
            days,
            saved: Instant::now(),
            dirty: false,
        }
    }
    pub fn add(&mut self, day: i64, down: u64, up: u64) {
        if down == 0 && up == 0 {
            return;
        }
        let entry = self.days.entry(day).or_default();
        entry.0 = entry.0.saturating_add(down);
        entry.1 = entry.1.saturating_add(up);
        self.days.retain(|d, _| *d > day - KEEP_DAYS);
        self.dirty = true;
    }
    /// Writes at most once a minute unless `now` is set, so a crash loses little and disks rest.
    pub fn save(&mut self, now: bool) {
        if !self.dirty || (!now && self.saved.elapsed().as_secs() < 60) {
            return;
        }
        self.saved = Instant::now();
        let write = || -> std::io::Result<()> {
            let dir = self.path.parent().ok_or(std::io::ErrorKind::NotFound)?;
            std::fs::create_dir_all(dir)?;
            let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
            serde_json::to_writer(&mut tmp, &self.days)?;
            tmp.persist(&self.path)?;
            Ok(())
        };
        if write().is_ok() {
            self.dirty = false;
        }
    }
    pub fn summary(&self, today: i64) -> Summary {
        let (y, m, _) = crate::logs::civil(today);
        let get = |d: i64| self.days.get(&d).copied().unwrap_or_default();
        let month = self
            .days
            .range(today - 31..=today)
            .filter(|(d, _)| {
                let (dy, dm, _) = crate::logs::civil(**d);
                (dy, dm) == (y, m)
            })
            .fold((0u64, 0u64), |a, (_, v)| {
                (a.0.saturating_add(v.0), a.1.saturating_add(v.1))
            });
        Summary {
            today: get(today),
            month,
            days: (today - SHOWN_DAYS + 1..=today)
                .map(|d| {
                    let (down, up) = get(d);
                    (d, down, up)
                })
                .collect(),
        }
    }
}

/// Today's day number in local time.
pub fn today() -> i64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    (now + utc_offset(now)).div_euclid(86400)
}

/// `HH:MM:SS` of a Unix time, in local time.
pub fn clock(time: u64) -> String {
    let t = time as i64;
    let s = (t + utc_offset(t)).rem_euclid(86400);
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

#[cfg(unix)]
fn utc_offset(now: i64) -> i64 {
    let t = now as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are valid for the call; localtime_r is thread safe.
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return 0;
    }
    tm.tm_gmtoff as i64
}

#[cfg(windows)]
fn utc_offset(_now: i64) -> i64 {
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let mut info: TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the structure is owned and writable for the call.
    let kind = unsafe { GetTimeZoneInformation(&mut info) };
    let bias = match kind {
        2 => info.Bias + info.DaylightBias,
        1 => info.Bias + info.StandardBias,
        0 => info.Bias,
        _ => return 0,
    };
    -i64::from(bias) * 60
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_session_survives_a_forced_save_and_month_rollover() {
        let dir = tempfile::tempdir().unwrap();
        let load = || History::load(dir.path());
        let mut history = load();
        let last = 19782; // 2024-02-29
        history.add(last, 2499, 489);
        history.save(false);
        assert_eq!(load().summary(last).today, (0, 0));

        history.save(true);
        let mut next = load();
        assert_eq!(next.summary(last).today, (2499, 489));
        assert_eq!(next.summary(last + 1).month, (0, 0));
        next.add(last + 1, 71, 23);
        next.save(true);
        next.save(true);
        let after = load().summary(last + 1);
        assert_eq!(after.month, (71, 23));
        assert_eq!(after.today, after.month);
        assert_eq!(after.days[after.days.len() - 2], (last, 2499, 489));
    }

    #[test]
    fn sums_days_months_and_prunes_old_entries() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = History::load(dir.path());
        // 2024-02-29 is day 19782; 2024-01-31 is 19753.
        h.add(19753, 5, 1);
        h.add(19781, 10, 2);
        h.add(19782, 7, 3);
        h.add(19782, 1, 1);
        let s = h.summary(19782);
        assert_eq!(s.today, (8, 4));
        assert_eq!(s.month, (18, 6));
        assert_eq!(s.days.len(), 30);
        assert_eq!(s.days.last(), Some(&(19782, 8, 4)));
        assert_eq!(s.days[0].0, 19753);
        h.save(true);
        let mut again = History::load(dir.path());
        assert_eq!(again.summary(19782), s);
        again.add(19782 + 90, 1, 1);
        assert_eq!(again.days.len(), 1);
        // An empty history still yields known zero totals; the default does not.
        assert!(s.is_computed());
        let empty = tempfile::tempdir().unwrap();
        assert!(History::load(empty.path()).summary(19782).is_computed());
        assert!(!Summary::default().is_computed());
    }
}
