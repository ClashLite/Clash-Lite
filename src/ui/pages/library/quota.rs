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

pub(super) fn active_quota_section(q: &QuotaView) -> AnyElement {
    let f = &t().files;
    if q.total > 0 {
        let ring_rgb = if q.near_limit { 0xedb774 } else { accent_hex() };
        let ring_svg = crate::ui::dashboard::usage_ring_svg(q.percent, ring_rgb, edge_hex());
        let (rem_num, rem_unit) = split_metric(bytes(q.remain));
        let ring = view()
            .w(px(94.))
            .h(px(94.))
            .flex_shrink(0.)
            .items_center()
            .justify_center()
            .child(
                view().absolute().inset_0().child(
                    canvas(nsh_core::svg::drawing(&ring_svg).unwrap_or_default())
                        .w(px(94.))
                        .h(px(94.)),
                ),
            )
            .child(
                view()
                    .items_center()
                    .child(
                        text(format!("{}%", q.percent))
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if q.near_limit { warn_color() } else { ink() }),
                    )
                    .child(text(f.used_short).text_size(px(11.)).text_color(muted())),
            );
        let remaining_block = view()
            .gap(px(2.))
            .child(
                text(f.remaining_traffic)
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
            .child(
                view()
                    .flex_row()
                    .items_end()
                    .gap(px(6.))
                    .child(
                        text(rem_num)
                            .text_size(px(28.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(if q.near_limit { warn_color() } else { ink() }),
                    )
                    .when(!rem_unit.is_empty(), |v| {
                        v.child(
                            text(rem_unit)
                                .pb(px(4.))
                                .text_size(px(15.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted()),
                        )
                    }),
            )
            .child(
                text(f.usage(bytes(q.used), bytes(q.total)))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            );
        return view()
            .py(px(16.))
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(20.))
            .child(ring)
            .child(remaining_block)
            .when_some(q.expiry_date.clone(), |v, date| {
                let expired = q.expired;
                v.child(view().flex_1().min_w(px(8.))).child(
                    view()
                        .border_l_1()
                        .border_color(edge())
                        .pl(px(20.))
                        .pr(px(10.))
                        .gap(px(4.))
                        .child(
                            text(f.expiry_date)
                                .text_size(px(TEXT_CAPTION))
                                .text_color(muted()),
                        )
                        .child(
                            text(if expired { f.expired(date) } else { date })
                                .text_size(px(16.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if expired { danger_color() } else { ink() }),
                        ),
                )
            })
            .into_element();
    }
    if q.has_details() {
        return view()
            .py(px(14.))
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(24.))
            .when(q.used > 0, |v| {
                v.child(
                    view()
                        .gap(px(2.))
                        .child(
                            text(f.used_short)
                                .text_size(px(TEXT_CAPTION))
                                .text_color(muted()),
                        )
                        .child(
                            text(bytes(q.used))
                                .text_size(px(16.))
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                )
            })
            .when_some(q.expiry_date.clone(), |v, date| {
                let expired = q.expired;
                v.child(
                    view()
                        .gap(px(2.))
                        .child(
                            text(f.expiry_date)
                                .text_size(px(TEXT_CAPTION))
                                .text_color(muted()),
                        )
                        .child(
                            text(if expired { f.expired(date) } else { date })
                                .text_size(px(16.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if expired { danger_color() } else { ink() }),
                        ),
                )
            })
            .into_element();
    }
    view().h(px(12.)).into_element()
}

pub(super) fn compact_quota_strip(q: &QuotaView, age_text: &str) -> impl IntoElement {
    let f = &t().files;
    let fill_ratio = (f32::from(q.percent) / 100.).clamp(0.02, 1.0);
    view()
        .pt(px(11.))
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(14.))
        .when(q.total > 0, |v| {
            v.child(
                view()
                    .flex_1()
                    .min_w(px(120.))
                    .h(px(4.))
                    .rounded(px(PILL_RADIUS))
                    .bg(tone(0x353b45, 0xe2e6ee))
                    .overflow_hidden()
                    .child(
                        view()
                            .h_full()
                            .w(relative(fill_ratio))
                            .rounded(px(PILL_RADIUS))
                            .bg(if q.near_limit { warn_color() } else { accent() }),
                    ),
            )
            .child(
                text(f.remaining_short(bytes(q.remain)))
                    .text_size(px(TEXT_CAPTION))
                    .font_weight(if q.near_limit {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if q.near_limit { warn_color() } else { muted() }),
            )
        })
        .when(q.total == 0 && q.used > 0, |v| {
            v.child(
                text(f.used(bytes(q.used)))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
        })
        .when_some(q.expiry_date.clone(), |v, date| {
            let expired = q.expired;
            v.child(
                text(if expired {
                    f.expired(date)
                } else {
                    f.expires(date)
                })
                .text_size(px(TEXT_CAPTION))
                .text_color(if expired { danger_color() } else { muted() }),
            )
        })
        .when(q.total == 0, |v| v.child(view().flex_1()))
        .child(
            text(age_text.to_owned())
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        )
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
