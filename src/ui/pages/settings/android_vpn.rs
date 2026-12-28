//! Android VPN settings UI (MTU and per-app proxy routing).
//!
//! Settings are persisted to `<filesDir>/android_vpn.json`. Changing any
//! setting while the VPN is active restarts the tunnel so the updated
//! `VpnService.Builder` rules take effect immediately.

use super::*;
use clashlite::platform::android::{self, AndroidVpnSettings, InstalledApp};

fn persist_and_maybe_reconnect(i: Inputs, next: &AndroidVpnSettings) {
    let Some(dir) = android::data_dir() else {
        i.notify_error(&t().settings.android_vpn.save_failed("data_dir unavailable"));
        return;
    };
    match android::save_vpn_settings(dir, next) {
        Ok(()) => {
            i.notify_success(t().settings.android_vpn.saved);
            if session::status().network.tun() {
                session::send(Message::Network(clashlite::network::Mode::Local));
                session::send(Message::Network(clashlite::network::Mode::Tun));
            }
        }
        Err(err) => i.notify_error(&t().settings.android_vpn.save_failed(err)),
    }
}

pub(super) fn android_vpn_section(i: Inputs, narrow: bool) -> AnyElement {
    let initial = android::data_dir()
        .map(android::load_vpn_settings)
        .unwrap_or_default();
    let cfg = signal(initial.clone());
    let mtu_text = signal(initial.mtu.to_string());
    let mtu_error = signal(false);
    let battery_ignored = signal(android::is_ignoring_battery_optimizations());
    let apps = signal(Vec::<InstalledApp>::new());
    let apps_loaded = signal(false);
    let loading = signal(false);
    let search = signal(String::new());
    let show_system = signal(false);

    let a = &t().settings.android_vpn;

    let mtu_row = view()
        .child(b4_row(
            a.mtu,
            Some(a.mtu_hint.to_owned()),
            view().w(px(110.)).flex_row().child(field(mtu_text, "1500")),
        ))
        .child(dynamic(move || {
            let current_mtu = cfg.get().mtu.to_string();
            let draft = mtu_text.get();
            view().when(draft != current_mtu, |v| {
                v.pb_2().child(
                    view()
                        .flex_row()
                        .gap_2()
                        .justify_end()
                        .child(action(t().common.cancel, true, move || {
                            mtu_text.set(cfg.get_untracked().mtu.to_string());
                            mtu_error.set(false);
                        }))
                        .child(primary_action(t().common.save, true, move || {
                            let raw = mtu_text.get_untracked();
                            let parsed = raw
                                .trim()
                                .parse::<u16>()
                                .ok()
                                .filter(|v| (1280..=9000).contains(v));
                            let Some(mtu) = parsed else {
                                mtu_error.set(true);
                                i.notify_warn(t().settings.android_vpn.mtu_invalid);
                                return;
                            };
                            mtu_error.set(false);
                            let mut next = cfg.get_untracked();
                            next.mtu = mtu;
                            cfg.set(next.clone());
                            persist_and_maybe_reconnect(i, &next);
                        })),
                )
            })
        }))
        .when(mtu_error.get(), |v| v.child(warning(a.mtu_invalid)));

    let per_app_body = dynamic(move || {
        let state = cfg.get();
        let a = &t().settings.android_vpn;
        let mut col = view().gap_2();
        col = col.child(b4_toggle(
            a.per_app,
            Some(a.per_app_hint.to_owned()),
            state.per_app_enable,
            true,
            move || {
                let mut next = cfg.get_untracked();
                next.per_app_enable = !next.per_app_enable;
                cfg.set(next.clone());
                persist_and_maybe_reconnect(i, &next);
            },
        ));
        if !state.per_app_enable {
            return col.into_element();
        }
        let mode_bar = home_segmented(
            "android-vpn-mode",
            SegmentSize::Default,
            vec![
                SegmentSpec::new(a.blacklist, !state.per_app_whitelist, true, move || {
                    let mut next = cfg.get_untracked();
                    if next.per_app_whitelist {
                        next.per_app_whitelist = false;
                        cfg.set(next.clone());
                        persist_and_maybe_reconnect(i, &next);
                    }
                }),
                SegmentSpec::new(a.whitelist, state.per_app_whitelist, true, move || {
                    let mut next = cfg.get_untracked();
                    if !next.per_app_whitelist {
                        next.per_app_whitelist = true;
                        cfg.set(next.clone());
                        persist_and_maybe_reconnect(i, &next);
                    }
                }),
            ],
        );
        col = col.child(b4_row(a.mode, None, mode_bar));
        col = col.child(setting_item(
            view()
                .py_2()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(subtle(a.selected(state.per_app_packages.len())))
                .child(action(
                    if loading.get() {
                        a.loading
                    } else {
                        a.load_apps
                    },
                    !loading.get(),
                    move || {
                        loading.set(true);
                        let (tx, rx) = async_channel::bounded(1);
                        std::thread::spawn(move || {
                            let mut list = android::list_installed_apps();
                            list.sort_by(|x, y| {
                                x.label
                                    .to_lowercase()
                                    .cmp(&y.label.to_lowercase())
                                    .then_with(|| x.package.cmp(&y.package))
                            });
                            let _ = tx.send_blocking(list);
                        });
                        run_task(i.owner, async move {
                            if let Ok(list) = rx.recv().await {
                                apps.set(list);
                                apps_loaded.set(true);
                            }
                            loading.set(false);
                        });
                    },
                )),
        ));
        if apps_loaded.get() {
            col = col.child(field(search, a.search)).child(b4_toggle(
                a.show_system,
                None,
                show_system.get(),
                true,
                move || show_system.set(!show_system.get_untracked()),
            ));
            let query = search.get().trim().to_lowercase();
            let include_sys = show_system.get();
            let list = apps.get();
            let mut filtered: Vec<InstalledApp> = list
                .into_iter()
                .filter(|app| {
                    (include_sys || !app.system || state.per_app_packages.contains(&app.package))
                        && (query.is_empty()
                            || app.label.to_lowercase().contains(&query)
                            || app.package.to_lowercase().contains(&query))
                })
                .collect();
            if filtered.is_empty()
                && include_sys
                && query.contains('.')
                && query.len() <= 255
                && query
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
                && android::installed_package(&query)
            {
                filtered.push(InstalledApp {
                    package: query.clone(),
                    label: query,
                    system: true,
                });
            }
            if filtered.is_empty() {
                col = col.child(subtle(a.empty_apps));
            } else {
                let mut rows = view().gap(px(4.));
                for app in filtered {
                    let pkg = app.package.clone();
                    let label = app.label;
                    let sub = app.package;
                    let checked = state.per_app_packages.contains(&pkg);
                    rows = rows.child(setting_item(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .py(px(6.))
                            .child(
                                view()
                                    .flex_1()
                                    .gap(px(2.))
                                    .child(
                                        text(label)
                                            .text_size(px(TEXT_BODY))
                                            .text_color(ink())
                                            .number_of_lines(1),
                                    )
                                    .child(
                                        text(sub)
                                            .text_size(px(TEXT_CAPTION))
                                            .text_color(muted())
                                            .number_of_lines(1),
                                    ),
                            )
                            .child(switch(a.per_app, checked, true, move || {
                                let mut next = cfg.get_untracked();
                                if let Some(pos) =
                                    next.per_app_packages.iter().position(|p| p == &pkg)
                                {
                                    next.per_app_packages.remove(pos);
                                } else {
                                    next.per_app_packages.push(pkg.clone());
                                }
                                next = next.normalized();
                                cfg.set(next.clone());
                                persist_and_maybe_reconnect(i, &next);
                            })),
                    ));
                }
                col = col.child(rows);
            }
        }
        col.into_element()
    });

    let boot_row = dynamic(move || {
        let state = cfg.get();
        let a = &t().settings.android_vpn;
        b4_toggle(
            a.boot_remind,
            Some(a.boot_remind_hint.to_owned()),
            state.auto_connect_boot,
            true,
            move || {
                let mut next = cfg.get_untracked();
                next.auto_connect_boot = !next.auto_connect_boot;
                cfg.set(next.clone());
                let _ = android::set_auto_connect_on_boot(next.auto_connect_boot);
                match android::data_dir() {
                    Some(dir) => match android::save_vpn_settings(dir, &next) {
                        Ok(()) => i.notify_success(t().settings.android_vpn.saved),
                        Err(err) => i.notify_error(&t().settings.android_vpn.save_failed(err)),
                    },
                    None => i.notify_error(
                        &t().settings.android_vpn.save_failed("data_dir unavailable"),
                    ),
                }
            },
        )
    });

    let battery_row = dynamic(move || {
        let ignored = battery_ignored.get();
        let a = &t().settings.android_vpn;
        b4_row(
            a.battery,
            Some(a.battery_hint.to_owned()),
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .when(ignored, |v| {
                    v.child(
                        text(a.battery_ok)
                            .text_size(px(TEXT_CAPTION))
                            .text_color(mint()),
                    )
                })
                .child(action(a.battery_request, true, move || {
                    let _ = android::request_ignore_battery_optimizations();
                    battery_ignored.set(android::is_ignoring_battery_optimizations());
                })),
        )
    });

    split_section(
        ICON_GLOBE,
        a.title,
        false,
        false,
        narrow,
        view()
            .gap(px(2.))
            .child(mtu_row)
            .child(boot_row)
            .child(battery_row)
            .child(per_app_body)
            .into_element(),
    )
    .into_element()
}
