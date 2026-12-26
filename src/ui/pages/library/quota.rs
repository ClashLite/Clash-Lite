use super::*;

pub(in crate::ui) fn age(time: u64) -> String {
    let f = &t().files;
    if time == 0 {
        return f.never_updated.into();
    }
    match clashlite::subscriptions::now().saturating_sub(time) {
        0..60 => f.just_updated.into(),
        v @ 60..3600 => f.minutes_ago(v / 60),
        v @ 3600..86400 => f.hours_ago(v / 3600),
        v => f.days_ago(v / 86400),
    }
}
pub(in crate::ui) fn usage_line(u: &clashlite::subscriptions::Usage, now: u64) -> String {
    let f = &t().files;
    let mut parts = Vec::new();
    if u.total > 0 {
        parts.push(f.usage(super::super::bytes(u.used()), super::super::bytes(u.total)));
    } else if u.used() > 0 {
        parts.push(f.used(super::super::bytes(u.used())));
    }
    if let Some(expire) = u.expire {
        let (y, m, d) = clashlite::logs::civil((expire / 86400) as i64);
        let date = format!("{y}-{m:02}-{d:02}");
        parts.push(if expire <= now {
            f.expired(date)
        } else {
            f.expires(date)
        });
    }
    parts.join("  ·  ")
}
pub(super) fn interval(s: &str) -> Result<Option<u32>, &'static str> {
    if s.trim().is_empty() {
        return Ok(None);
    }
    s.trim()
        .parse::<u32>()
        .ok()
        .filter(|n| (1..=10080).contains(n))
        .map(Some)
        .ok_or(t().subscription.interval_range)
}
/// What removing this card means for the enabled configuration, and whether the
/// service accepts the removal right now.
pub(super) fn remove_hint(
    card: &clashlite::subscriptions::Card,
    cards: &[clashlite::subscriptions::Card],
    running: bool,
) -> (String, bool) {
    let f = &t().files;
    if cards.len() <= 1 {
        return (
            if running {
                f.remove_last_running.into()
            } else {
                f.remove_last_stopped.into()
            },
            !running,
        );
    }
    if !card.active {
        return (f.remove_keeps_active.into(), true);
    }
    // The service falls back to the first card left.
    let next = cards
        .iter()
        .find(|c| c.id != card.id)
        .map_or_else(String::new, |c| c.name.clone());
    (f.remove_replaces_active(&next), true)
}

pub(super) struct QuotaView {
    pub(super) total: u64,
    pub(super) used: u64,
    pub(super) remain: u64,
    pub(super) percent: u8,
    pub(super) near_limit: bool,
    pub(super) expiry_date: Option<String>,
    pub(super) expired: bool,
}

impl QuotaView {
    pub(super) fn from_usage(usage: Option<clashlite::subscriptions::Usage>, now: u64) -> Self {
        let Some(u) = usage else {
            return Self {
                total: 0,
                used: 0,
                remain: 0,
                percent: 0,
                near_limit: false,
                expiry_date: None,
                expired: false,
            };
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
                let (y, m, d) = clashlite::logs::civil((ts / 86400) as i64);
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

    pub(super) fn has_details(&self) -> bool {
        self.total > 0 || self.used > 0 || self.expiry_date.is_some()
    }
}

fn split_metric(formatted: String) -> (String, String) {
    match formatted.split_once(' ') {
        Some((num, unit)) => (num.to_owned(), unit.to_owned()),
        None => (formatted, String::new()),
    }
}

pub(super) fn remaining_ratio(q: &QuotaView) -> f32 {
    if q.total == 0 {
        0.0
    } else {
        (q.remain as f32 / q.total as f32).clamp(0.0, 1.0)
    }
}

/// Unified quota readout and thin remaining-traffic bar shared by active and inactive cards.
pub(super) fn quota_body(q: &QuotaView) -> AnyElement {
    let f = &t().files;
    let has_left = q.total > 0 || q.used > 0;
    let stats_row = view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .items_end()
        .gap(px(12.))
        .when(q.total > 0, |v| {
            let (rem_num, rem_unit) = split_metric(bytes(q.remain));
            let suffix = if rem_unit.is_empty() {
                f.remaining_unit_suffix.to_owned()
            } else {
                format!("{rem_unit} {}", f.remaining_unit_suffix)
            };
            v.child(
                view()
                    .flex_row()
                    .items_end()
                    .gap(px(6.))
                    .child(
                        text(rem_num)
                            .text_size(px(TEXT_PAGE))
                            .font_weight(crate::ui::components::weight_bold())
                            .text_color(if q.near_limit { warn_color() } else { ink() }),
                    )
                    .child(
                        text(suffix)
                            .pb(px(1.))
                            .text_size(px(TEXT_SMALL))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(muted()),
                    ),
            )
        })
        .when(q.total == 0 && q.used > 0, |v| {
            v.child(
                text(f.used(bytes(q.used)))
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
            )
        })
        .when(has_left && q.expiry_date.is_some(), |v| {
            v.child(view().flex_1().min_w(px(8.)))
        })
        .when_some(q.expiry_date.clone(), |v, date| {
            let expired = q.expired;
            let color = if expired { danger_color() } else { muted() };
            v.child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .pb(px(1.))
                    .child(symbol(CALENDAR, 14., color))
                    .child(
                        text(if expired {
                            f.expired(date)
                        } else {
                            f.expires(date)
                        })
                        .number_of_lines(1)
                        .text_size(px(TEXT_SMALL))
                        .text_color(color),
                    ),
            )
        });
    if q.total > 0 {
        let ratio = remaining_ratio(q);
        let tip = f.usage_tooltip(bytes(q.total), bytes(q.used), q.percent, bytes(q.remain));
        let bar = view()
            .test_id("library-quota-bar")
            .w_full()
            .pt(px(10.))
            .tooltip(icon_tooltip(tip))
            .child(
                view()
                    .w_full()
                    .h(px(3.))
                    .rounded(px(PILL_RADIUS))
                    .bg(tone(0x353b45, 0xe8ebf0))
                    .overflow_hidden()
                    .when(ratio > 0.0, |track| {
                        track.child(
                            view()
                                .h_full()
                                .w(relative(ratio))
                                .rounded(px(PILL_RADIUS))
                                .bg(if q.near_limit { warn_color() } else { accent() }),
                        )
                    }),
            );
        return view().w_full().child(stats_row).child(bar).into_element();
    }
    stats_row.into_element()
}

pub(in crate::ui) fn profile_columns(width: usize) -> usize {
    ((width + 12) / 326).max(1)
}
#[test]
fn quota_view_clamps_overuse_and_treats_the_expiry_instant_as_expired() {
    use clashlite::subscriptions::Usage;
    let now = 1_700_000_000;
    let over = QuotaView::from_usage(
        Some(Usage {
            upload: 60,
            download: 90,
            total: 100,
            expire: Some(now),
        }),
        now,
    );
    assert_eq!(over.percent, 100);
    assert_eq!(over.remain, 0);
    assert!(over.near_limit);
    assert!(over.expired);
    let almost = QuotaView::from_usage(
        Some(Usage {
            upload: 0,
            download: 89,
            total: 100,
            expire: Some(now + 1),
        }),
        now,
    );
    assert_eq!(almost.percent, 89);
    assert!(!almost.near_limit);
    assert!(!almost.expired);
    let unlimited = QuotaView::from_usage(
        Some(Usage {
            upload: 5,
            download: 5,
            total: 0,
            expire: None,
        }),
        now,
    );
    assert_eq!(unlimited.percent, 0);
    assert_eq!(unlimited.remain, 0);
    assert!(!unlimited.near_limit);
    assert!(unlimited.has_details());
    assert_eq!(remaining_ratio(&over), 0.0);
    assert_eq!(remaining_ratio(&unlimited), 0.0);
    assert!((remaining_ratio(&almost) - 0.11).abs() < 0.001);
}

#[test]
fn remaining_ratio_handles_normal_exhausted_overused_and_unknown() {
    use clashlite::subscriptions::Usage;
    let now = 1_700_000_000;
    let sample = QuotaView::from_usage(
        Some(Usage {
            upload: 0,
            download: 13_239,
            total: 20_000,
            expire: None,
        }),
        now,
    );
    assert!((remaining_ratio(&sample) - 0.33805).abs() < 0.001);
    assert_eq!(sample.percent, 66);

    let full = QuotaView::from_usage(
        Some(Usage {
            upload: 0,
            download: 0,
            total: 100,
            expire: None,
        }),
        now,
    );
    assert_eq!(remaining_ratio(&full), 1.0);

    let exhausted = QuotaView::from_usage(
        Some(Usage {
            upload: 50,
            download: 50,
            total: 100,
            expire: None,
        }),
        now,
    );
    assert_eq!(remaining_ratio(&exhausted), 0.0);
    assert_eq!(exhausted.percent, 100);
}
#[test]
fn split_metric_splits_at_the_first_space() {
    assert_eq!(
        split_metric("1.00 GiB".into()),
        (String::from("1.00"), String::from("GiB"))
    );
    assert_eq!(
        split_metric("a b c".into()),
        (String::from("a"), String::from("b c"))
    );
    assert_eq!(
        split_metric("42".into()),
        (String::from("42"), String::new())
    );
    assert_eq!(split_metric(String::new()), (String::new(), String::new()));
}
#[test]
fn age_labels_never_and_relative_boundaries() {
    let f = &t().files;
    let now = clashlite::subscriptions::now();
    assert_eq!(age(0), f.never_updated.to_owned());
    assert_eq!(age(u64::MAX), f.just_updated.to_owned());
    assert_eq!(age(now - 30), f.just_updated.to_owned());
    assert_eq!(age(now - 120), f.minutes_ago(2));
    assert_eq!(age(now - 7_200), f.hours_ago(2));
    assert_eq!(age(now - 172_800), f.days_ago(2));
}
