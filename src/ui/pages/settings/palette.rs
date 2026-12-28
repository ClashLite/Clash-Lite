//! The picker edits a draft. Only Save commits the original 24-bit RGB value.
use super::*;

fn hsv(rgb: u32) -> (f32, f32, f32) {
    let [r, g, b] = [16, 8, 0].map(|shift: u32| ((rgb >> shift) & 255) as f32 / 255.);
    let max = r.max(g).max(b);
    let delta = max - r.min(g).min(b);
    if delta == 0. {
        return (0., 0., max);
    }
    let h = if max == r {
        (g - b) / delta
    } else if max == g {
        2. + (b - r) / delta
    } else {
        4. + (r - g) / delta
    };
    (h.rem_euclid(6.) / 6., delta / max, max)
}

fn rgb(h: f32, s: f32, v: f32) -> u32 {
    let channel = |n: f32| {
        let k = (n + h * 6.) % 6.;
        (255. * v * (1. - s * k.min(4. - k).clamp(0., 1.))).round() as u32
    };
    (channel(5.) << 16) | (channel(3.) << 8) | channel(1.)
}

fn picker(i: Inputs, initial: u32) -> impl IntoElement {
    let state = signal(hsv(initial));
    let width = signal(260f32);
    effect(move || {
        if let Some(c) = clashlite::preferences::parse_accent_hex(&i.accent_hex.get()) {
            let (h, s, v) = state.get_untracked();
            if rgb(h, s, v) != c {
                state.set(hsv(c));
            }
        }
    });
    let plane = move |strip: bool| {
        let height = if strip { 24. } else { 126. };
        let update = move |e: &ResponderEvent| {
            let x = (e.location.x.0 / width.get_untracked()).clamp(0., 1.);
            let (h, s, v) = state.get_untracked();
            let (h, s, v) = if strip {
                (x, s, v)
            } else {
                (h, x, 1. - (e.location.y.0 / height).clamp(0., 1.))
            };
            state.set((h, s, v));
            i.accent_hex
                .set(clashlite::preferences::format_accent_hex(rgb(h, s, v)));
        };
        let mut panel = view()
            .relative()
            .w_full()
            .h(px(height))
            .rounded(px(10.))
            .overflow_hidden()
            .claim_touches(TouchClaim::on_start().capture())
            .keep_touches(true)
            .on_responder_grant(update)
            .on_responder_move(update)
            .on_responder_release(update);
        if strip {
            panel = panel.flex_row();
            for j in 0..6 {
                panel = panel.child(
                    view()
                        .flex_1()
                        .h_full()
                        .bg_linear_to_r()
                        .gradient_from(fixed(rgb(j as f32 / 6., 1., 1.)))
                        .gradient_to(fixed(rgb((j + 1) as f32 / 6., 1., 1.))),
                );
            }
        } else {
            panel = panel
                .bg_linear_to_r()
                .gradient_from(fixed(0xffffff))
                .gradient_to(move || fixed(rgb(state.get().0, 1., 1.)))
                .child(
                    view()
                        .absolute()
                        .inset_0()
                        .bg_linear_to_b()
                        .gradient_from(with_alpha(fixed(0), 0))
                        .gradient_to(fixed(0)),
                );
        }
        panel.child(
            view()
                .absolute()
                .w(px(17.))
                .h(px(17.))
                .rounded_full()
                .border_2()
                .border_color(fixed(0xffffff))
                .bg(move || {
                    let (h, s, v) = state.get();
                    fixed(if strip { rgb(h, 1., 1.) } else { rgb(h, s, v) })
                })
                .left(move || {
                    let (h, s, _) = state.get();
                    px((width.get() * if strip { h } else { s } - 8.5)
                        .clamp(0., (width.get() - 17.).max(0.)))
                })
                .top(move || {
                    px(if strip {
                        3.5
                    } else {
                        ((1. - state.get().2) * height - 8.5).clamp(0., height - 17.)
                    })
                })
                .pointer_events(PointerEvents::None),
        )
    };
    view()
        .w_full()
        .max_w_full()
        .gap_3()
        .on_layout(move |b: &nsh_core::Bounds<nsh_core::Points>| {
            if b.size.width.0 > 0. {
                width.set(b.size.width.0);
            }
        })
        .child(plane(false))
        .child(plane(true))
}

pub(super) fn dialog(i: Inputs) -> impl IntoElement {
    dynamic(move || {
        if !i.accent_dialog.get() {
            return view().into_element();
        }
        let st = &t().settings.basic;
        let close = move || i.accent_dialog.set(false);
        let initial = accent_hex();
        let save = move || {
            let Some(color) =
                clashlite::preferences::parse_accent_hex(&i.accent_hex.get_untracked())
            else {
                i.notify_warn(st.accent_invalid);
                return;
            };
            session::send(Message::Set(Change::Accent(Some(color))));
            close();
        };
        popup_sized(
            360.,
            view()
                .gap_3()
                .child(dialog_title(t().settings.custom_accent, close))
                .child(picker(i, initial))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            view()
                                .w(px(24.))
                                .h(px(24.))
                                .rounded_full()
                                .border_1()
                                .border_color(edge())
                                .bg(move || {
                                    fixed(
                                        clashlite::preferences::parse_accent_hex(
                                            &i.accent_hex.get(),
                                        )
                                        .unwrap_or(initial),
                                    )
                                }),
                        )
                        .child(view().flex_1().child(field_submit(
                            i.accent_hex,
                            st.accent_hex,
                            save,
                        )))
                        .child(compact(st.accent_reset, true, move || {
                            session::send(Message::Set(Change::Accent(None)));
                            close();
                        })),
                )
                .child(dialog_footer(vec![
                    action(t().common.cancel, true, close).into_element(),
                    primary_action(t().common.save, true, save).into_element(),
                ])),
            close,
        )
        .into_element()
    })
}

#[test]
fn hsv_preserves_selected_rgb() {
    for value in (0..=0xffffff)
        .step_by(257)
        .chain([0xff69b4, 0xff0088, 0xffffff, 0x000000])
    {
        let (h, s, v) = hsv(value);
        assert_eq!(rgb(h, s, v), value);
    }
}

#[cfg(test)]
mod popup_tests {
    use super::*;

    #[component]
    fn PalettePreview() -> impl IntoElement {
        let i = Inputs::new();
        i.accent_hex.set("#ff69b4".into());
        i.accent_dialog.set(true);
        view()
            .size_full()
            .child(super::super::appearance_overlays(i))
    }

    #[component]
    fn CardsPreview() -> impl IntoElement {
        let i = Inputs::new();
        i.dashboard.set(Some(Default::default()));
        view()
            .size_full()
            .child(super::super::appearance_overlays(i))
    }

    #[test]
    fn mobile_card_editor_toggles_resets_and_closes() {
        let _guard = crate::ui::tests::preview_session();
        let (tx, rx) = std::sync::mpsc::channel();
        session::bind_commands(tx);
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<CardsPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_viewport(nsh_core::Size::new(px(360.), px(800.)))
            .unwrap();
        app.wait_for("id:card-options").unwrap();
        let tr = t();
        app.press(&format!("id:card-options >> {}", tr.dashboard.sites))
            .unwrap();
        app.press(tr.dashboard.reset).unwrap();
        app.press(tr.common.close).unwrap();
        app.wait_for_gone("id:card-options", std::time::Duration::from_secs(2))
            .unwrap();
        let layouts: Vec<_> = rx
            .try_iter()
            .filter_map(|msg| match msg {
                Message::Set(Change::Dashboard(layout)) => Some(layout),
                _ => None,
            })
            .collect();
        assert_eq!(layouts.len(), 2);
        assert_ne!(layouts[0].sites, layouts[1].sites);
        assert_eq!(layouts[1], Default::default());
    }

    #[test]
    fn mobile_palette_saves_exact_preview_rgb() {
        let _guard = crate::ui::tests::preview_session();
        let (tx, rx) = std::sync::mpsc::channel();
        session::bind_commands(tx);
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<PalettePreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_viewport(nsh_core::Size::new(px(320.), px(700.)))
            .unwrap();
        app.wait_for(t().settings.custom_accent).unwrap();
        app.press(t().common.save).unwrap();
        app.wait_for_gone(
            t().settings.custom_accent,
            std::time::Duration::from_secs(2),
        )
        .unwrap();
        assert!(
            rx.try_iter()
                .any(|msg| matches!(msg, Message::Set(Change::Accent(Some(0xff69b4)))))
        );
    }

    #[test]
    fn mobile_palette_dismisses_without_applying_the_draft() {
        let _guard = crate::ui::tests::preview_session();
        let initial = session::status().prefs.accent;
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<PalettePreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_viewport(nsh_core::Size::new(px(320.), px(700.)))
            .unwrap();
        let title = t().settings.custom_accent;
        app.wait_for(title).unwrap();
        let button = app
            .screen()
            .layout(t().common.save)
            .unwrap()
            .unwrap()
            .bounds;
        assert!(button.origin.x.0 >= 0. && button.origin.x.0 + button.size.width.0 <= 320.);
        app.press(t().common.cancel).unwrap();
        app.wait_for_gone(title, std::time::Duration::from_secs(2))
            .unwrap();
        assert_eq!(session::status().prefs.accent, initial);
    }
}
