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

pub(super) fn picker(i: Inputs, initial: u32) -> impl IntoElement {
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
