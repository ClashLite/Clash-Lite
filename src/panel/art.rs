use super::*;
use gpui::{PathBuilder, Pixels, point};

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Home,
    Proxy,
    Files,
    Links,
    Rules,
    Logs,
    Test,
    Settings,
    Power,
    Up,
    Down,
}

fn stroke(window: &mut Window, path: PathBuilder, color: u32) {
    if let Ok(path) = path.build() {
        window.paint_path(path, rgba(color))
    }
}

pub(super) fn icon(kind: Icon, color: u32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            use Icon::*;
            let lines: &[&[u8]] = match kind {
                Home => &[&[
                    3, 10, 12, 3, 21, 10, 21, 20, 15, 20, 15, 14, 9, 14, 9, 20, 3, 20, 3, 10,
                ]],
                Proxy => &[
                    &[2, 9, 5, 7, 9, 6, 15, 6, 19, 7, 22, 9],
                    &[5, 13, 9, 11, 15, 11, 19, 13],
                    &[8, 17, 11, 16, 13, 16, 16, 17],
                    &[11, 20, 13, 20],
                ],
                Files => &[
                    &[
                        4, 5, 10, 5, 12, 7, 20, 7, 21, 8, 21, 19, 20, 20, 4, 20, 3, 19, 3, 6, 4, 5,
                    ],
                    &[3, 10, 21, 10],
                ],
                Links => &[
                    &[6, 13, 8, 11, 11, 11, 14, 14],
                    &[
                        9, 15, 6, 12, 6, 9, 11, 4, 14, 3, 17, 4, 20, 7, 20, 10, 16, 14,
                    ],
                    &[
                        15, 9, 18, 12, 18, 15, 13, 20, 10, 21, 7, 20, 4, 17, 4, 14, 8, 10,
                    ],
                ],
                Rules => &[
                    &[5, 21, 5, 5, 18, 5],
                    &[14, 1, 18, 5, 14, 9],
                    &[5, 19, 10, 14, 21, 14],
                    &[17, 10, 21, 14, 17, 18],
                ],
                Logs => &[
                    &[5, 3, 19, 3, 20, 4, 20, 20, 19, 21, 5, 21, 4, 20, 4, 4, 5, 3],
                    &[8, 8, 16, 8],
                    &[8, 12, 16, 12],
                    &[8, 16, 13, 16],
                ],
                Test => &[&[1, 12, 6, 12, 10, 3, 14, 21, 18, 12, 23, 12]],
                Settings => &[
                    &[2, 7, 6, 7],
                    &[11, 7, 22, 7],
                    &[2, 17, 13, 17],
                    &[18, 17, 22, 17],
                ],
                Power => &[&[12, 2, 12, 12]],
                Up => &[&[5, 11, 12, 4, 19, 11], &[12, 4, 12, 21]],
                Down => &[&[5, 13, 12, 20, 19, 13], &[12, 20, 12, 3]],
            };
            let mut p = PathBuilder::stroke(px(1.55));
            let at = |x: f32, y: f32| {
                b.origin + point(b.size.width * (x / 24.), b.size.height * (y / 24.))
            };
            for line in lines {
                for (i, v) in line.as_chunks::<2>().0.iter().enumerate() {
                    let pt = at(v[0] as f32, v[1] as f32);
                    if i == 0 { p.move_to(pt) } else { p.line_to(pt) }
                }
            }
            let mut arc = |x: f32, y: f32, r: f32, start: f32| {
                for i in 0..=40 {
                    let a = start + (std::f32::consts::TAU - 2. * start) * i as f32 / 40.;
                    let pt = at(x + r * a.sin(), y - r * a.cos());
                    if i == 0 { p.move_to(pt) } else { p.line_to(pt) }
                }
            };
            match kind {
                Settings => {
                    arc(8.5, 7., 2.5, 0.);
                    arc(15.5, 17., 2.5, 0.)
                }
                Power => arc(12., 12., 9., 0.51),
                _ => (),
            }
            stroke(w, p, (color << 8) | 255);
        },
    )
    .size(px(19.))
    .flex_none()
}

// Decorative contour lines, independent of traffic samples.
pub(super) fn waves(dark: bool) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            for i in 0..22 {
                let t = i as f32 / 21.;
                let mut p = PathBuilder::stroke(px(0.85));
                for j in 0..=100 {
                    let x = j as f32 / 100.;
                    let y = 0.52
                        + (0.12 + 0.22 * t) * (x * 7.2 + 1.9 * t).sin()
                        + 0.12 * (x * 13. - 2. * t).sin();
                    let pt = b.origin + point(b.size.width * x, b.size.height * y);
                    if j == 0 { p.move_to(pt) } else { p.line_to(pt) }
                }
                stroke(w, p, if dark { 0x91adff50 } else { 0x386cdd42 });
            }
        },
    )
    .w_full()
    .h(px(76.))
}
pub(super) fn plot(samples: Vec<[u64; 2]>, colors: [u32; 2], line: u32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b: Bounds<Pixels>, _, w, _| {
            let mut grid = PathBuilder::stroke(px(1.));
            for i in 0..=3 {
                let a = b.origin + point(px(0.), b.size.height * (i as f32 / 3.));
                grid.move_to(a);
                grid.line_to(a + point(b.size.width, px(0.)));
            }
            stroke(w, grid, line);
            if samples.len() < 2 {
                return;
            }
            let peak = samples.iter().flatten().max().copied().unwrap_or(0).max(1) as f32;
            for (k, c) in colors.into_iter().enumerate() {
                let mut p = PathBuilder::stroke(px(1.8));
                for (i, s) in samples.iter().rev().enumerate() {
                    let pt = b.origin
                        + point(
                            b.size.width * (1. - i as f32 / (LIMIT - 1) as f32),
                            b.size.height * (1. - s[k] as f32 / peak),
                        );
                    if i == 0 { p.move_to(pt) } else { p.line_to(pt) }
                }
                stroke(w, p, (c << 8) | 255);
            }
        },
    )
    .h(px(70.))
    .w_full()
}
