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
    let quota = QuotaView::from_usage(Some(*u), now);
    if let Some(date) = quota.expiry_date {
        parts.push(if quota.expired {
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

pub(super) use clashlite::subscriptions::Quota as QuotaView;

fn compact_bytes(value: u64) -> String {
    let formatted = bytes(value);
    match formatted.split_once(' ') {
        Some((num, unit)) => {
            let trimmed = num.strip_suffix(".00").unwrap_or(num);
            format!("{trimmed} {unit}")
        }
        None => formatted,
    }
}

/// Human-friendly auto-update cadence label preserving exact interval semantics.
pub(super) fn format_auto_interval(minutes: Option<u32>, remote: bool) -> String {
    let f = &t().files;
    if !remote {
        return f.local.to_owned();
    }
    match minutes {
        None => f.manual_update.to_owned(),
        Some(1440) => f.auto_daily.to_owned(),
        Some(10080) => f.auto_weekly.to_owned(),
        Some(m) if m > 1440 && m % 1440 == 0 => f.auto_every_days(m / 1440),
        Some(m) if m >= 60 && m % 60 == 0 => f.auto_every_hours(m / 60),
        Some(m) => f.auto_every(m),
    }
}

fn split_metric(formatted: String) -> (String, String) {
    match formatted.split_once(' ') {
        Some((num, unit)) => (num.to_owned(), unit.to_owned()),
        None => (formatted, String::new()),
    }
}

/// Pure-text quota readout, 4px remaining-traffic bar, and expiry + cadence footer row.
pub(super) fn quota_body(
    q: &QuotaView,
    active: bool,
    minutes: Option<u32>,
    remote: bool,
    expiring_soon: bool,
) -> AnyElement {
    let f = &t().files;
    let mut section = view().w_full().flex_col().gap(px(8.));

    if q.total > 0 {
        let (rem_num, rem_unit) = split_metric(bytes(q.remain));
        let num_color = if q.near_limit { warn_color() } else { ink() };
        let ratio = q.remaining_ratio();
        let tip = f.usage_tooltip(bytes(q.total), bytes(q.used), q.percent, bytes(q.remain));
        let bar_fill = if q.near_limit {
            warn_color()
        } else if active {
            accent()
        } else {
            progress_muted_fill()
        };

        let quota_row = view()
            .w_full()
            .flex_row()
            .flex_wrap()
            .items_end()
            .justify_between()
            .gap_2()
            .child(
                view()
                    .flex_row()
                    .items_end()
                    .gap(px(5.))
                    .child(
                        text(f.remaining_prefix)
                            .pb(px(1.))
                            .text_size(px(TEXT_BODY))
                            .text_color(muted()),
                    )
                    .child(
                        text(rem_num)
                            .text_size(px(TEXT_METRIC))
                            .font_weight(crate::ui::components::weight_semibold())
                            .text_color(num_color),
                    )
                    .when(!rem_unit.is_empty(), |v| {
                        v.child(
                            text(rem_unit)
                                .pb(px(1.))
                                .text_size(px(TEXT_BODY))
                                .text_color(muted()),
                        )
                    }),
            )
            .child(
                text(f.total_traffic(compact_bytes(q.total)))
                    .pb(px(1.))
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
            );
        let bar = view()
            .test_id("library-quota-bar")
            .w_full()
            .tooltip(icon_tooltip(tip))
            .child(
                view()
                    .w_full()
                    .h(px(4.))
                    .rounded(px(PILL_RADIUS))
                    .bg(progress_track())
                    .overflow_hidden()
                    .when(ratio > 0.0, |track| {
                        track.child(
                            view()
                                .h_full()
                                .w(relative(ratio))
                                .rounded(px(PILL_RADIUS))
                                .bg(bar_fill),
                        )
                    }),
            );

        section = section.child(quota_row).child(bar);
    } else if q.used > 0 {
        let unlimited_row = view()
            .w_full()
            .flex_row()
            .flex_wrap()
            .items_end()
            .justify_between()
            .gap_2()
            .child(
                text(f.used(bytes(q.used)))
                    .text_size(px(TEXT_BODY))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ink()),
            )
            .child(
                text(f.unlimited_traffic)
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
            );
        section = section.child(unlimited_row);
    }

    let expiry_el = q.expiry_date.clone().map(|date| {
        let color = if q.expired {
            danger_color()
        } else if expiring_soon {
            warn_color()
        } else {
            muted()
        };
        text(if q.expired {
            f.expired(date)
        } else {
            f.expires(date)
        })
        .number_of_lines(1)
        .text_size(px(TEXT_SMALL))
        .text_color(color)
    });
    let freq_text = format_auto_interval(minutes, remote);
    let dates_row = view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .pt(px(2.))
        .when_some(expiry_el, |v, el| v.child(el))
        .when(q.expiry_date.is_none(), |v| v.child(view()))
        .child(
            text(freq_text)
                .number_of_lines(1)
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        );

    section.child(dates_row).into_element()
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
    assert_eq!(over.remaining_ratio(), 0.0);
    assert_eq!(unlimited.remaining_ratio(), 0.0);
    assert!((almost.remaining_ratio() - 0.11).abs() < 0.001);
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
    assert!((sample.remaining_ratio() - 0.33805).abs() < 0.001);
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
    assert_eq!(full.remaining_ratio(), 1.0);

    let exhausted = QuotaView::from_usage(
        Some(Usage {
            upload: 50,
            download: 50,
            total: 100,
            expire: None,
        }),
        now,
    );
    assert_eq!(exhausted.remaining_ratio(), 0.0);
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

#[test]
fn format_auto_interval_maps_common_cadences_and_preserves_custom_minutes() {
    let f = &t().files;
    assert_eq!(format_auto_interval(None, false), f.local);
    assert_eq!(format_auto_interval(None, true), f.manual_update);
    assert_eq!(format_auto_interval(Some(1440), true), f.auto_daily);
    assert_eq!(format_auto_interval(Some(10080), true), f.auto_weekly);
    assert_eq!(format_auto_interval(Some(360), true), f.auto_every_hours(6));
    assert_eq!(format_auto_interval(Some(2880), true), f.auto_every_days(2));
    assert_eq!(format_auto_interval(Some(45), true), f.auto_every(45));
    assert_eq!(compact_bytes(512 * 1024 * 1024 * 1024), "512 GiB");
}
