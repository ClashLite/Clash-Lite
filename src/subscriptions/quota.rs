//! Provider quotas use UTC on every client. A missing cap still permits a
//! usage or expiry readout, but has no measurable remaining fraction.
use super::Usage;

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Quota {
    pub total: u64,
    pub used: u64,
    pub remain: u64,
    pub percent: u8,
    pub near_limit: bool,
    pub expiry_date: Option<String>,
    pub expired: bool,
}

impl Quota {
    pub fn from_usage(usage: Option<Usage>, now: u64) -> Self {
        let Some(u) = usage else {
            return Self::default();
        };
        let used = u.used();
        let total = u.total;
        let remain = total.saturating_sub(used);
        let percent = if total > 0 {
            ((used as f64 / total as f64) * 100.)
                .round()
                .clamp(0., 100.) as u8
        } else {
            0
        };
        let (expiry_date, expired) = match u.expire {
            Some(ts) => {
                let (y, m, d) = crate::logs::civil((ts / 86400) as i64);
                (Some(format!("{y}-{m:02}-{d:02}")), ts <= now)
            }
            None => (None, false),
        };
        Self {
            total,
            used,
            remain,
            percent,
            near_limit: total > 0 && percent >= 90,
            expiry_date,
            expired,
        }
    }

    pub fn has_details(&self) -> bool {
        self.total > 0 || self.used > 0 || self.expiry_date.is_some()
    }
    pub fn remaining_ratio(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.remain as f32 / self.total as f32).clamp(0.0, 1.0)
        }
    }
}
