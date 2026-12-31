use super::*;

/// Evaluates a cubic Bézier curve `y(x)` for `x` in `[0.0, 1.0]`.
fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    if x <= 0. {
        return 0.;
    }
    if x >= 1. {
        return 1.;
    }
    let sample = |a: f32, b: f32, t: f32| {
        let inv = 1. - t;
        3. * inv * inv * t * a + 3. * inv * t * t * b + t * t * t
    };
    let deriv = |a: f32, b: f32, t: f32| {
        let inv = 1. - t;
        3. * inv * inv * a + 6. * inv * t * (b - a) + 3. * t * t * (1. - b)
    };
    let mut t = x;
    for _ in 0..6 {
        let err = sample(x1, x2, t) - x;
        if err.abs() < 1e-4 {
            break;
        }
        let d = deriv(x1, x2, t);
        if d.abs() < 1e-5 {
            break;
        }
        t = (t - err / d).clamp(0., 1.);
    }
    sample(y1, y2, t)
}

#[cfg(not(target_os = "android"))]
fn ease_sidebar(progress: f32) -> f32 {
    match SIDEBAR_EASING {
        nsh_core::animation::Easing::Bezier(x1, y1, x2, y2) => {
            cubic_bezier(x1, y1, x2, y2, progress)
        }
        _ => progress,
    }
}

#[cfg(not(target_os = "android"))]
#[derive(Clone, Copy)]
pub(super) struct SidebarAnim {
    /// Visual collapsed state kept in sync with the pane motion so labels
    /// slide out/in cleanly under the opaque content pane.
    pub(super) shown_small: Signal<bool>,
    /// Live animated rail width in DIPs (`SIDEBAR_COLLAPSED_WIDTH` ..= `SIDEBAR_WIDTH`).
    /// Driving the spacer width per frame moves and resizes the left rail and
    /// right content pane together without start- or end-of-animation jumps.
    pub(super) rail_width: Signal<f32>,
    /// Cached label opacity derived from `rail_width`, updated only when the
    /// clamped value actually changes so idle ends do not wake 11 label closures.
    label_opacity: Signal<f32>,
    /// Unified expand progress `p ∈ [0, 1]` derived directly from `rail_width`
    /// (`0` = collapsed, `1` = expanded) so the status stack shares the exact
    /// same easing curve and timeline as the sidebar curtain.
    pub(super) expand_progress: Signal<f32>,
    /// Expanded header + proxy rows opacity (`smoothstep(0.80, 1.0, p)`).
    pub(super) info_opacity: Signal<f32>,
    /// Rate stack-to-row morph, chevron arc & sparkline reveal (`smoothstep(0.42, 0.89, p)`).
    pub(super) rate_progress: Signal<f32>,
    /// Latest measured shell width in DIPs.
    shell_width: Signal<f32>,
    /// True while a frame-by-frame transition is running so `on_layout` does
    /// not fight an animated narrow-window resize.
    animating: Signal<bool>,
    target_small: Signal<bool>,
    generation: Signal<u64>,
    owner: Owner,
}

#[cfg(not(target_os = "android"))]
fn set_cached_width(sig: Signal<f32>, next: f32) {
    let prev = sig.get_untracked();
    let endpoint = next == SIDEBAR_COLLAPSED_WIDTH || next == SIDEBAR_WIDTH;
    if (endpoint && prev != next) || (!endpoint && (next - prev).abs() >= 0.5) {
        sig.set(next);
    }
}

fn set_cached_f32(sig: Signal<f32>, next: f32) {
    let prev = sig.get_untracked();
    if (next - prev).abs() >= 0.005 || (next == 0. && prev != 0.) || (next == 1. && prev != 1.) {
        sig.set(next);
    }
}

/// Per-page projections of the service snapshot. The global `rev` bumped for
/// every shell change used to rebuild the mounted page body even when the
/// change touched none of its inputs (DNS edits while on Home, library
/// refreshes while on Test, ...). The shell instead bumps a page-local
/// revision only when that page's projection changes; a fresh mount always
/// reads the current snapshot itself, so pages not on screen need no bump.
/// Fields mirror exactly what each page body reads from `session::status()`
/// at build time (plus `groups_rev` where it reads `session::groups()`).
#[derive(Clone, PartialEq)]
struct HomePageSnapshot {
    phase: Phase,
    network: clashlite::network::Mode,
    proxy_owner: Option<clashlite::network::ProxyOwner>,
    proxy_authorizing: bool,
    tun_authorizing: bool,
    recovery: bool,
    error: Option<String>,
    network_error: Option<String>,
    available: bool,
    yaml_empty: bool,
    mode: clashlite::proxy::ProxyMode,
    endpoint: String,
    http_port: Option<u16>,
    proxy_started_at: u64,
    delay_node: Option<String>,
    delay_group: Option<String>,
    bandwidth_running: bool,
    restart_exhausted: bool,
    dashboard: clashlite::preferences::Dashboard,
    mixed_port: Option<std::num::NonZeroU16>,
    groups_rev: u64,
    library: clashlite::service::Library,
}

impl HomePageSnapshot {
    fn from_status(status: &clashlite::service::Status, groups_rev: u64) -> Self {
        Self {
            phase: status.phase,
            network: status.network,
            proxy_owner: status.system_proxy.as_ref().map(|p| p.owner),
            proxy_authorizing: status.proxy_authorizing,
            tun_authorizing: status.tun_authorizing,
            recovery: status.recovery,
            error: status.error.clone(),
            network_error: status.network_error.clone(),
            available: status.available,
            yaml_empty: status.yaml.is_empty(),
            mode: status.mode,
            endpoint: status.endpoint.clone(),
            http_port: status.http_port,
            proxy_started_at: status.proxy_started_at,
            delay_node: status.delay_node.clone(),
            delay_group: status.delay_group.clone(),
            bandwidth_running: status.bandwidth.running,
            restart_exhausted: status.restart_exhausted,
            dashboard: status.prefs.dashboard,
            mixed_port: status.prefs.mixed_port,
            groups_rev,
            library: (*status.library).clone(),
        }
    }
}

#[derive(Clone, PartialEq)]
struct FilesPageSnapshot {
    phase: Phase,
    library: clashlite::service::Library,
}

impl FilesPageSnapshot {
    fn from_status(status: &clashlite::service::Status) -> Self {
        Self {
            phase: status.phase,
            library: (*status.library).clone(),
        }
    }
}

#[derive(Clone, PartialEq)]
struct RulesPageSnapshot {
    phase: Phase,
    groups_rev: u64,
    library: clashlite::service::Library,
}

impl RulesPageSnapshot {
    fn from_status(status: &clashlite::service::Status, groups_rev: u64) -> Self {
        Self {
            phase: status.phase,
            groups_rev,
            library: (*status.library).clone(),
        }
    }
}

#[derive(Clone, PartialEq)]
struct TestPageSnapshot {
    phase: Phase,
    recovery: bool,
    network: clashlite::network::Mode,
    http_port: Option<u16>,
    testing: bool,
    bandwidth: clashlite::bandwidth::Report,
    version: String,
    error: Option<String>,
    network_error: Option<String>,
    system_proxy: Option<clashlite::network::SystemProxy>,
    repair: Option<clashlite::service::RepairReport>,
}

impl TestPageSnapshot {
    fn from_status(status: &clashlite::service::Status) -> Self {
        Self {
            phase: status.phase,
            recovery: status.recovery,
            network: status.network,
            http_port: status.http_port,
            testing: status.testing(),
            bandwidth: (*status.bandwidth).clone(),
            version: status.version.clone(),
            error: status.error.clone(),
            network_error: status.network_error.clone(),
            system_proxy: status.system_proxy.clone(),
            repair: status.repair.clone(),
        }
    }
}

#[cfg(not(target_os = "android"))]
impl SidebarAnim {
    fn new(initial_small: bool) -> Self {
        let width = if initial_small {
            SIDEBAR_COLLAPSED_WIDTH
        } else {
            SIDEBAR_WIDTH
        };
        let p = if initial_small { 0. } else { 1. };
        Self {
            shown_small: signal(initial_small),
            rail_width: signal(width),
            label_opacity: signal(p),
            expand_progress: signal(p),
            info_opacity: signal(p),
            rate_progress: signal(p),
            shell_width: signal(0.),
            animating: signal(false),
            target_small: signal(initial_small),
            generation: signal(0),
            owner: Owner::current(),
        }
    }

    // NSH e89cf5ff `animated_value`/`bind_opacity` cannot drive this
    // animation natively: `AnimationProp` (nsh-core animation/ops.rs) covers
    // opacity/colors/transform/sticky/canvas/component slots only -- there is
    // no width/height/left/top binding, and the rail width, the status
    // stack's layout closures (sidebar_status), and the OS window resize
    // (`set_bounds`) all need Rust-side values per frame. Reversing from the
    // current width (generation-guarded loop) is also exactly what the
    // manual loop provides. So the loop stays, but sub-0.5DIP width updates
    // no longer publish: endpoints always publish exactly, and the derived
    // opacities already cache at 0.005 via `set_cached_f32`.
    fn set_rail_width(self, width: f32) {
        set_cached_width(self.rail_width, width);
        let next_op = ((width - 86.) / 56.).clamp(0., 1.);
        set_cached_f32(self.label_opacity, next_op);
        let p = super::sidebar_status::expand_progress(width);
        set_cached_f32(self.expand_progress, p);
        set_cached_f32(self.info_opacity, super::sidebar_status::info_opacity(p));
        set_cached_f32(self.rate_progress, super::sidebar_status::rate_progress(p));
    }

    fn set_small(self, small: bool, animate: bool) {
        self.set_small_with_window(small, animate, None);
    }

    fn set_small_with_window(self, small: bool, animate: bool, target_win_width: Option<f32>) {
        if small == self.target_small.get_untracked() && animate && target_win_width.is_none() {
            return;
        }
        let target_rail = if small {
            SIDEBAR_COLLAPSED_WIDTH
        } else {
            SIDEBAR_WIDTH
        };
        self.target_small.set(small);
        let id = self.generation.get_untracked().wrapping_add(1);
        self.generation.set(id);
        if !animate || reduce_motion() {
            self.animating.set(false);
            self.set_rail_width(target_rail);
            self.shown_small.set(small);
            if let Some(w) = target_win_width {
                desktop::current_window().set_bounds(nsh_core::desktop::WindowFrame {
                    x: None,
                    y: None,
                    width: Some(px(w)),
                    height: None,
                    animated: Some(false),
                });
            }
            return;
        }
        // When expanding, reveal labels under the moving pane immediately so
        // they glide into view. When collapsing, keep labels drawn until the
        // pane finishes covering them so text never jumps or clips mid-motion.
        if !small {
            self.shown_small.set(false);
        }
        let from_rail = self.rail_width.get_untracked();
        let win_resize = target_win_width.and_then(|to| {
            let from = self.shell_width.get_untracked();
            (from > 0. && (to - from).abs() >= 1.).then_some((from, to))
        });
        if (target_rail - from_rail).abs() < 0.5 && win_resize.is_none() {
            self.animating.set(false);
            self.set_rail_width(target_rail);
            self.shown_small.set(small);
            return;
        }
        self.animating.set(true);
        let duration = std::time::Duration::from_millis(MOTION_PANEL as u64);
        let start = std::time::Instant::now();
        let mut last_win_w = win_resize.map(|(from_w, _)| from_w.round() as i32);
        run_task(self.owner, async move {
            loop {
                nsh_core::element::next_frame().await;
                if self.generation.get_untracked() != id {
                    return;
                }
                let raw = (start.elapsed().as_secs_f32() / duration.as_secs_f32()).clamp(0., 1.);
                let eased = ease_sidebar(raw);
                self.set_rail_width(from_rail + (target_rail - from_rail) * eased);
                if let Some((from_w, to_w)) = win_resize {
                    let next_w = if raw >= 1. {
                        to_w
                    } else {
                        from_w + (to_w - from_w) * eased
                    };
                    let rounded = next_w.round() as i32;
                    if raw >= 1. || last_win_w != Some(rounded) {
                        last_win_w = Some(rounded);
                        desktop::current_window().set_bounds(nsh_core::desktop::WindowFrame {
                            x: None,
                            y: None,
                            width: Some(px(next_w)),
                            height: None,
                            animated: Some(false),
                        });
                    }
                }
                if raw >= 1. {
                    self.set_rail_width(target_rail);
                    self.animating.set(false);
                    if small {
                        self.shown_small.set(true);
                    }
                    return;
                }
            }
        });
    }
}

fn header_actions(
    current: Page,
    rev: Signal<u64>,
    files_rev: Signal<u64>,
    section: Signal<Option<features::Tab>>,
    inputs: Inputs,
) -> AnyElement {
    match current {
        Page::Proxy => pages::groups::header_controls(inputs, inputs.proxy_rev).into_element(),
        Page::Home => {
            let hover = hover_fill();
            button()
                .test_id("home-edit-cards")
                .accessibility_label(t().shell.edit_cards)
                .on_press(move || {
                    inputs
                        .dashboard
                        .set(Some(session::status().prefs.dashboard))
                })
                .px(px(10.))
                .h(px(BTN_H))
                .flex_row()
                .items_center()
                .gap(px(6.))
                .rounded(px(CONTROL_RADIUS))
                .text_color(muted())
                .text_size(px(TEXT_SMALL))
                .cursor_pointer()
                .transition()
                .duration(MOTION_FAST)
                .hover(move |s| s.bg(hover).text_color(ink()))
                .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                .child(symbol(SLIDERS, 14., muted()))
                .child(text(t().shell.edit_cards).font_weight(FontWeight::MEDIUM))
                .into_element()
        }
        Page::Files => pages::library::header_controls(inputs, files_rev, section).into_element(),
        Page::Links => pages::links::header_controls(inputs, rev).into_element(),
        _ => view().into_element(),
    }
}

fn full_page_header(
    sections: [Signal<Option<features::Tab>>; 2],
    page: Signal<Page>,
    rev: Signal<u64>,
    files_rev: Signal<u64>,
    inputs: Inputs,
) -> impl IntoElement {
    dynamic(move || {
        let _ = inputs.locale_rev.get();
        let current = page.get();
        let active_section = match current {
            Page::Files => sections[0],
            _ => sections[1],
        };
        // Logs, Test, and main Settings draw their own headers.
        if matches!(current, Page::Logs | Page::Test)
            || (current == Page::Settings && active_section.get().is_none())
        {
            return view().into_element();
        }
        let title_node: AnyElement = match current {
            Page::Proxy => dynamic(move || {
                let _ = inputs.proxy_rev.get();
                let _ = inputs.locale_rev.get();
                let status = session::status();
                let label = if status.yaml.is_empty() {
                    t().groups.title
                } else {
                    let mode = if status.phase == Phase::Running {
                        status.mode
                    } else {
                        session::groups().map_or(status.mode, |g| g.mode)
                    };
                    match mode {
                        clashlite::proxy::ProxyMode::Rule => t().groups.title,
                        clashlite::proxy::ProxyMode::Global => t().groups.global_title,
                        clashlite::proxy::ProxyMode::Direct => t().groups.direct_title,
                    }
                };
                text(label)
                    .number_of_lines(1)
                    .font_weight(crate::ui::components::weight_semibold())
                    .text_size(px(TEXT_PAGE))
            })
            .into_element(),
            _ => {
                let label = pages().iter().find(|p| p.0 == current).map_or("", |p| p.1);
                text(label)
                    .number_of_lines(1)
                    .font_weight(crate::ui::components::weight_semibold())
                    .text_size(px(TEXT_PAGE))
                    .into_element()
            }
        };
        let row = view()
            .flex_row()
            .items_center()
            .gap_3()
            .min_h(px(BTN_H))
            .child(title_node)
            .when(current == Page::Links, |v| {
                v.child(pages::links::live_status(inputs))
            })
            .child(view().flex_1().min_w(px(0.)))
            .when(
                matches!(current, Page::Home | Page::Proxy | Page::Links)
                    || (matches!(current, Page::Files | Page::Settings)
                        && active_section.get().is_none()),
                |v| {
                    v.child(header_actions(
                        current,
                        rev,
                        files_rev,
                        active_section,
                        inputs,
                    ))
                },
            );
        let header = row.into_element();
        view()
            .items_center()
            .px_5()
            .pt_4()
            .pb_2()
            .child(view().w_full().max_w(px(CONTENT_MAX_WIDTH)).child(header))
            .into_element()
    })
}

pub(super) fn update_breakpoints(inputs: Inputs, width: usize, height: f32) {
    let set_bool = |sig: Signal<bool>, next: bool| {
        if next != sig.get_untracked() {
            sig.set(next);
        }
    };
    let set_usize = |sig: Signal<usize>, next: usize| {
        if next != sig.get_untracked() {
            sig.set(next);
        }
    };
    set_bool(inputs.home_two_col, dashboard::is_two_columns(width));
    set_bool(inputs.home_top_split, width >= 940);
    set_usize(inputs.probe_cols, pages::site_columns(width));
    set_usize(inputs.profile_cols, pages::profile_columns(width));
    set_usize(inputs.columns, pages::node_columns(width as f32));
    if height > 0. {
        set_usize(inputs.node_rows, pages::node_rows(height));
    }
    let links_tier = u8::from(width >= 1010) | (u8::from(width < 600) << 1);
    if links_tier != inputs.links_tier.get_untracked() {
        inputs.links_tier.set(links_tier);
    }
    set_bool(inputs.rules_wide, width >= 980);
}

#[cfg(not(target_os = "android"))]
pub(super) fn shell(
    open: Signal<bool>,
    page: Signal<Page>,
    rev: Signal<u64>,
    collapsed: Signal<bool>,
    inputs: Inputs,
) -> impl IntoElement {
    let links_running = pages::links::running(rev);
    let home_rev = signal(0u64);
    let files_rev = signal(0u64);
    let rules_rev = signal(0u64);
    let test_rev = signal(0u64);
    let last_home = stored(HomePageSnapshot::from_status(
        &session::status(),
        session::groups_rev(),
    ));
    let last_files = stored(FilesPageSnapshot::from_status(&session::status()));
    let last_rules = stored(RulesPageSnapshot::from_status(
        &session::status(),
        session::groups_rev(),
    ));
    let last_test = stored(TestPageSnapshot::from_status(&session::status()));
    // Re-seed the active page's baseline projection whenever navigation switches
    // pages: the fresh page mount already read the latest snapshot, so the first
    // unrelated `rev` bump after navigating must not compare against a stale one.
    effect(move || {
        let current = page.get();
        let status = session::status();
        let groups_rev = session::groups_rev();
        match current {
            Page::Home => {
                last_home.replace(HomePageSnapshot::from_status(&status, groups_rev));
            }
            Page::Files => {
                last_files.replace(FilesPageSnapshot::from_status(&status));
            }
            Page::Rules => {
                last_rules.replace(RulesPageSnapshot::from_status(&status, groups_rev));
            }
            Page::Test => {
                last_test.replace(TestPageSnapshot::from_status(&status));
            }
            _ => {}
        }
    });
    effect(move || {
        let _ = rev.get();
        let status = session::status();
        let groups_rev = session::groups_rev();
        let current = page.get_untracked();
        match current {
            Page::Home => {
                let next = HomePageSnapshot::from_status(&status, groups_rev);
                let changed = last_home.with(|prev| {
                    if *prev != next {
                        *prev = next;
                        true
                    } else {
                        false
                    }
                });
                if changed {
                    home_rev.set(home_rev.get_untracked().wrapping_add(1));
                }
            }
            Page::Files => {
                let next = FilesPageSnapshot::from_status(&status);
                let changed = last_files.with(|prev| {
                    if *prev != next {
                        *prev = next;
                        true
                    } else {
                        false
                    }
                });
                if changed {
                    files_rev.set(files_rev.get_untracked().wrapping_add(1));
                }
            }
            Page::Rules => {
                let next = RulesPageSnapshot::from_status(&status, groups_rev);
                let changed = last_rules.with(|prev| {
                    if *prev != next {
                        *prev = next;
                        true
                    } else {
                        false
                    }
                });
                if changed {
                    rules_rev.set(rules_rev.get_untracked().wrapping_add(1));
                }
            }
            Page::Test => {
                let next = TestPageSnapshot::from_status(&status);
                let changed = last_test.with(|prev| {
                    if *prev != next {
                        *prev = next;
                        true
                    } else {
                        false
                    }
                });
                if changed {
                    test_rev.set(test_rev.get_untracked().wrapping_add(1));
                }
            }
            _ => {}
        }
    });
    let _ = &open;
    effect(move || {
        let _ = inputs.home_tick.get();
        inputs.live_rate.set(session::rate());
    });
    effect(move || {
        let pages = [
            ("mod+1", Page::Home),
            ("mod+2", Page::Proxy),
            ("mod+3", Page::Files),
            ("mod+4", Page::Links),
            ("mod+5", Page::Rules),
            ("mod+6", Page::Logs),
            ("mod+7", Page::Test),
            ("mod+8", Page::Settings),
        ];
        for (keys, target) in pages {
            on_key_with(
                keys,
                KeyOptions {
                    when: nsh_core::keymap::When::Always,
                    ..Default::default()
                },
                move |_| navigate(page, target),
            );
        }
    });
    effect(move || {
        if page.get() == Page::Files && inputs.files.is_dismissible() {
            on_key_with(
                "escape",
                KeyOptions {
                    when: nsh_core::keymap::When::Always,
                    ..Default::default()
                },
                move |_| inputs.files.dismiss(),
            );
        }
    });
    effect(move || {
        if page.get() == Page::Proxy {
            on_key_with(
                "escape",
                KeyOptions {
                    when: nsh_core::keymap::When::Always,
                    ..Default::default()
                },
                move |_| {
                    if inputs.proxy_modal.get_untracked() == Some(0) {
                        inputs.proxy_modal.set(None);
                    }
                },
            );
            on_key_with(
                "mod+f",
                KeyOptions {
                    when: nsh_core::keymap::When::Always,
                    ..Default::default()
                },
                move |_| {
                    if !session::status().yaml.is_empty() {
                        inputs.proxy_search_open.set(true);
                        inputs
                            .proxy_search_focus
                            .set(inputs.proxy_search_focus.get_untracked().wrapping_add(1));
                    }
                },
            );
        }
    });
    effect(move || {
        if page.get() == Page::Proxy
            && inputs.proxy_search_open.get()
            && !inputs.custom.modal_open()
            && inputs.node_detail.get().is_none()
        {
            on_key_with(
                "escape",
                KeyOptions {
                    when: nsh_core::keymap::When::Always,
                    ..Default::default()
                },
                move |_| {
                    inputs.proxy.clear();
                    inputs.proxy_search_open.set(false);
                },
            );
        }
    });
    effect(move || {
        if page.get() == Page::Settings {
            on_key_with(
                "mod+f",
                KeyOptions {
                    when: nsh_core::keymap::When::Always,
                    ..Default::default()
                },
                move |_| inputs.settings_search_open.set(true),
            );
        }
    });
    effect(move || {
        if page.get() == Page::Settings
            && (inputs.settings_search_open.get() || !inputs.settings_query.get().is_empty())
        {
            on_key_with(
                "escape",
                KeyOptions {
                    when: nsh_core::keymap::When::Always,
                    ..Default::default()
                },
                move |_| {
                    inputs.settings_query.set(String::new());
                    inputs.settings_search_open.set(false);
                },
            );
        }
    });
    // Rebuilding content on a service notification must not close the editor.
    let sections = [signal(None), signal(None)];
    let laid_out = signal(false);
    let sidebar_anim = SidebarAnim::new(collapsed.get_untracked() || inputs.narrow.get_untracked());
    let make_body_frame = move || {
        view().flex_1().child(
            view()
                .flex_1()
                .w_full()
                .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
                    let width = (frame.size.width.0 - 40.).clamp(0., CONTENT_MAX_WIDTH) as usize;
                    if width == 0 {
                        return;
                    }
                    // Update each page's breakpoint signal independently so dragging
                    // or gliding the sidebar never triggers pixel-by-pixel page rebuilds.
                    update_breakpoints(inputs, width, frame.size.height.0);
                })
                .child(dynamic(move || {
                    let current = page.get();
                    // Settings, Logs, Links, and Proxy manage their own targeted
                    // revisions and keep their mounted search/scroll controls
                    // across unrelated service updates.
                    if current == Page::Proxy {
                        let _ = inputs.proxy_rev.get();
                    } else if current == Page::Links {
                        links_running.get();
                    } else if current == Page::Home {
                        let _ = home_rev.get();
                    } else if current == Page::Files {
                        let _ = files_rev.get();
                    } else if current == Page::Rules {
                        let _ = rules_rev.get();
                    } else if current == Page::Test {
                        let _ = test_rev.get();
                    } else if (current != Page::Settings || sections[1].get().is_some())
                        && current != Page::Logs
                    {
                        let _ = rev.get();
                    }
                    let _ = inputs.locale_rev.get();
                    let save_failed = inputs.save_failed.get();
                    let main_settings = current == Page::Settings;
                    let content = page_body(page, inputs, sections, rev);
                    page_content(current, content, save_failed, main_settings)
                })),
        )
    };
    let make_root = move || {
        // Continuous full-width lightweight top bar. On macOS the traffic lights
        // sit at the left with the sidebar toggle right beside them; on every
        // desktop the brand row sits underneath in the sidebar, aligned with
        // the nav items instead of competing with the window controls.
        let toggle = view().window_drag(false).child(
            top_sidebar_toggle(
                move || collapsed.get() || inputs.narrow.get(),
                inputs.locale_rev,
                true,
                move || {
                    let was_small = collapsed.get_untracked() || inputs.narrow.get_untracked();
                    if was_small {
                        collapsed.set(false);
                        let widen = if inputs.narrow.get_untracked() {
                            inputs.narrow.set(false);
                            Some(NARROW_WINDOW)
                        } else {
                            None
                        };
                        sidebar_anim.set_small_with_window(false, true, widen);
                    } else {
                        collapsed.set(true);
                        sidebar_anim.set_small(true, true);
                    }
                },
            )
            .into_element(),
        );
        #[cfg(target_os = "macos")]
        let top_bar = title_bar()
            .test_id("content-title-bar")
            .h(px(TITLE_BAR_HEIGHT))
            .flex_row()
            .items_center()
            .bg(rail())
            .pl(px(86.))
            .child(toggle)
            .child(view().flex_1());
        #[cfg(not(target_os = "macos"))]
        let top_bar = title_bar()
            .test_id("content-title-bar")
            .h(px(TITLE_BAR_HEIGHT))
            .flex_row()
            .items_center()
            .bg(rail())
            .pl(px(24.))
            .child(toggle)
            .child(view().flex_1())
            .child(dynamic(move || {
                let _ = inputs.locale_rev.get();
                window_buttons()
            }));
        let pane = view()
            .test_id("content-pane")
            .flex_1()
            .min_w(px(0.))
            .bg(backdrop())
            .border_t_1()
            .border_l_1()
            .border_color(edge())
            .rounded_tl(px(14.))
            .child(full_page_header(sections, page, rev, files_rev, inputs))
            .child(view().flex_1().child(make_body_frame()));
        // Keep the background independent of traffic samples. Replacing a
        // window-sized leaf forces Direct2D to invalidate the entire window.
        let frame = view().flex_1().bg(rail()).test_id("shell-frame");
        frame
            .text_color(ink())
            .text_size(px(TEXT_BODY))
            .on_layout(move |frame: &nsh_core::Bounds<nsh_core::Points>| {
                if frame.size.width.0 <= 0. {
                    return;
                }
                if (frame.size.width.0 - sidebar_anim.shell_width.get_untracked()).abs() >= 0.5 {
                    sidebar_anim.shell_width.set(frame.size.width.0);
                }
                let first = !laid_out.get_untracked();
                if first {
                    laid_out.set(true);
                }
                if sidebar_anim.animating.get_untracked() {
                    return;
                }
                let narrow = frame.size.width.0 < NARROW_WINDOW;
                if narrow != inputs.narrow.get_untracked() {
                    inputs.narrow.set(narrow);
                    sidebar_anim.set_small(collapsed.get_untracked() || narrow, !first);
                }
            })
            .child(top_bar)
            .child(
                view()
                    .flex_1()
                    .flex_row()
                    .overflow_hidden()
                    .child(sidebar_overlay(page, sidebar_anim, inputs))
                    .child(
                        view()
                            .pointer_events(PointerEvents::None)
                            .w(move || px(sidebar_anim.rail_width.get())),
                    )
                    .child(pane),
            )
    };
    // Palette colors are adaptive, so flipping the theme patches styles in
    // place without rebuilding the frame or the mounted page.
    view()
        .flex_1()
        .font_family(ui_font_stack())
        .child(with_overlays(
            make_root(),
            page,
            inputs,
            sidebar_anim.shell_width,
        ))
}

// Apply the stack above the shell and overlays. Explicit mono and emoji
// families in children retain their own shaping and metrics.
// macOS uses the native system font stack (SF Pro + PingFang SC); Windows and
// Linux stay on the bundled MiSans variable font with fallbacks.
pub(super) fn ui_font_stack() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "system-ui, PingFang SC"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "MiSans VF, MiSans, Inter, Microsoft YaHei UI, PingFang SC, system-ui"
    }
}

pub(super) fn with_overlays(
    root: View,
    page: Signal<Page>,
    inputs: Inputs,
    shell_width: Signal<f32>,
) -> View {
    let toast_motion = motion();
    let toast_content_motion = motion();
    let last_toast_seq = signal(0u64);
    let last_anim_kind = signal(0u8);
    let card_size = signal((0.0_f32, 0.0_f32));
    root.child(dynamic(move || {
        let _ = inputs.update_overlay_rev.get();
        let _ = inputs.locale_rev.get();
        let current = page.get();
        let status = session::status();
        let available = !status.update_prompt && !status.update_confirm;
        let overlays = view();
        #[cfg(target_os = "android")]
        let overlays = overlays.when(current == Page::Settings && available, |v| {
            v.child(pages::settings::appearance_overlays(inputs))
        });
        overlays
            .when(current == Page::Home && available, |v| {
                v.when_some(inputs.dashboard.get(), |v, draft| {
                    v.child(dashboard::editor(inputs.dashboard, draft))
                })
            })
            .when(status.update_prompt || status.update_confirm, |v| {
                v.child(pages::update_dialog(inputs.expanded_update_note))
            })
    }))
    .child(dynamic(move || {
        let active = inputs.toast_state.get();
        let kind = inputs.toast_anim_kind.get();
        let reduced = reduce_motion();
        let Some(active) = active else {
            return view();
        };
        let seq = active.seq;
        let level = active.request.level;
        let message = active.request.text.clone();
        if seq != last_toast_seq.get_untracked() || kind != last_anim_kind.get_untracked() {
            last_toast_seq.set(seq);
            last_anim_kind.set(kind);
            match kind {
                1 => {
                    toast_motion.entering(motion::toast_enter_spec(reduced));
                }
                2 => {
                    toast_motion.entering(motion::toast_exit_spec(reduced));
                }
                3 => {
                    toast_content_motion.entering(motion::toast_swap_in_spec(reduced));
                }
                _ => {}
            }
        }
        let max_w = (shell_width.get() - 32.).clamp(160., toast::TOAST_MAX_WIDTH);
        let live_region = if level == toast::ToastLevel::Error {
            nsh_core::LiveRegion::Assertive
        } else {
            nsh_core::LiveRegion::Polite
        };
        let icon_el = if level == toast::ToastLevel::Working {
            svg(cached_svg(LOADER))
                .w(px(toast::TOAST_ICON_SIZE))
                .h(px(toast::TOAST_ICON_SIZE))
                .text_color(toast::level_icon_color(level))
                .when(!reduced, |s| s.animate_spin())
                .into_element()
        } else {
            svg(cached_svg(toast::level_svg(level)))
                .w(px(toast::TOAST_ICON_SIZE))
                .h(px(toast::TOAST_ICON_SIZE))
                .text_color(toast::level_icon_color(level))
                .into_element()
        };
        let border_canvas = canvas(move || {
            let (w, h) = card_size.get();
            if w <= 4. || h <= 4. || level == toast::ToastLevel::Working {
                return nsh_core::canvas::Drawing::default();
            }
            let is_dark = inputs.toast_dark.get();
            let progress = inputs.toast_progress.get();
            toast::countdown_border_drawing(
                w,
                h,
                toast::TOAST_RADIUS,
                toast::TOAST_STROKE_WIDTH,
                progress,
                toast::level_border_hex(level, is_dark),
                reduce_motion(),
            )
        })
        .absolute()
        .inset_0()
        .pointer_events(PointerEvents::None)
        .on_layout(move |bounds: &nsh_core::Bounds<nsh_core::Points>| {
            let w = bounds.size.width.0;
            let h = bounds.size.height.0;
            if w > 0. && h > 0. {
                let prev = card_size.get_untracked();
                if (w - prev.0).abs() >= 0.25 || (h - prev.1).abs() >= 0.25 {
                    card_size.set((w, h));
                }
            }
        });

        let card_bg = tone(0x1f2228, 0xffffff);
        let card_edge = tone(0x363b45, 0xe2e6ed);

        view()
            .absolute()
            .left(px(0.))
            .right(px(0.))
            .top(move || {
                #[cfg(target_os = "android")]
                {
                    px(safe_area().top.0.max(24.) + 56.)
                }
                #[cfg(not(target_os = "android"))]
                {
                    px(TITLE_BAR_HEIGHT - 20.)
                }
            })
            .items_center()
            .pointer_events(PointerEvents::None)
            .child(
                view()
                    .test_id("floating-toast")
                    .relative()
                    .min_h(px(toast::TOAST_HEIGHT))
                    .max_w(px(max_w))
                    .px(px(toast::TOAST_PAD_X))
                    .py(px(8.))
                    .rounded(px(toast::TOAST_RADIUS))
                    .bg(card_bg)
                    .shadow_sm()
                    .pointer_events(PointerEvents::None)
                    .accessibility_live_region(move || live_region)
                    .bind_motion(&toast_motion)
                    .child(
                        view()
                            .absolute()
                            .inset_0()
                            .rounded(px(toast::TOAST_RADIUS))
                            .border_1()
                            .border_color(card_edge)
                            .pointer_events(PointerEvents::None),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(toast::TOAST_GAP))
                            .bind_motion(&toast_content_motion)
                            .child(icon_el)
                            .child(
                                text(message)
                                    .test_id("floating-toast-text")
                                    .text_color(ink())
                                    .text_size(px(toast::TOAST_FONT_SIZE))
                                    .font_weight(weight_semibold())
                                    .number_of_lines(2)
                                    .max_w(px((max_w
                                        - toast::TOAST_PAD_X * 2.
                                        - toast::TOAST_ICON_SIZE
                                        - toast::TOAST_GAP)
                                        .max(80.))),
                            ),
                    )
                    .child(border_canvas),
            )
    }))
}

pub(super) fn page_content(
    current: Page,
    content: AnyElement,
    save_failed: bool,
    main_settings: bool,
) -> AnyElement {
    let banner = |v: View| {
        v.when(save_failed, |v| {
            v.child(
                view()
                    .px_4()
                    .py_3()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(with_alpha(danger_color(), 24))
                    .border_1()
                    .border_color(danger_color())
                    .child(text(t().shell.save_failed).text_color(danger_color())),
            )
        })
    };
    let pad_x = if cfg!(target_os = "android") {
        12.
    } else {
        20.
    };
    #[cfg(target_os = "android")]
    if current == Page::Proxy {
        // The node list owns its scroll viewport. Keep the footer above the dock.
        return view()
            .flex_1()
            .min_h(px(0.))
            .px(px(pad_x))
            .pt(px(12.))
            .pb(move || px(super::shell_mobile::dock_space() + 2.))
            .items_center()
            .child(
                banner(
                    view()
                        .w_full()
                        .max_w(px(CONTENT_MAX_WIDTH))
                        .flex_1()
                        .min_h(px(0.))
                        .gap_2(),
                )
                .child(content),
            )
            .into_element();
    }
    // Connections scrolls a virtualized table inside its card so the toolbar and
    // table header stay put.
    if current == Page::Links {
        let frame = view()
            .flex_1()
            .px(px(pad_x))
            .pt(px(if cfg!(target_os = "android") { 12. } else { 4. }))
            .pb(px(if cfg!(target_os = "android") {
                14.
            } else {
                20.
            }))
            .items_center();
        let panel = view().flex_1().w_full().max_w(px(CONTENT_MAX_WIDTH));
        return frame
            .child(panel.child(banner(view().flex_1().gap_3()).child(content)))
            .into_element();
    }
    // Logs and main Settings own their full pane height so their top chrome/fade
    // reaches the pane edge while the scroll track stays flush on the right.
    if current == Page::Logs || main_settings {
        return view()
            .flex_1()
            .when(!cfg!(target_os = "android"), |v| v.rounded_tl(px(14.)))
            .overflow_hidden()
            .when(save_failed && !main_settings, |v| {
                v.child(
                    view()
                        .px(px(pad_x))
                        .pt_3()
                        .items_center()
                        .child(banner(view().w_full().max_w(px(CONTENT_MAX_WIDTH)))),
                )
            })
            .child(content)
            .into_element();
    }
    // Keep the scroll track flush with the right edge of the pane on every
    // scrollable page while page content stays centered inside `CONTENT_MAX_WIDTH`.
    let scroll_id = match current {
        Page::Home => "home-scroll",
        Page::Proxy => "proxy-scroll",
        Page::Files => "files-scroll",
        Page::Rules => "rules-scroll",
        Page::Test => "test-scroll",
        Page::Settings => "settings-scroll",
        Page::Links | Page::Logs => unreachable!(),
    };
    let frame = view().px(px(pad_x)).pt_1().pb_5().items_center();
    #[cfg(target_os = "android")]
    let frame = frame
        .pt(px(12.))
        .pb(move || px(super::shell_mobile::dock_space()));
    scroll()
        .test_id(scroll_id)
        .flex_1()
        .scrollbar(!cfg!(target_os = "android"))
        .child(frame.child(
            banner(view().w_full().max_w(px(CONTENT_MAX_WIDTH)).gap_3().pb_3()).child(content),
        ))
        .into_element()
}
/// Positions the sidebar nav pill vertically for `current`.
fn sidebar_pill_y(current: Page) -> Option<f32> {
    let mut y = 0.0_f32;
    let mut prev = false;
    for (id, _) in pages() {
        if id == Page::Settings {
            continue;
        }
        if prev {
            y += 2.;
        }
        if id == Page::Links {
            // my_2 (8 + 8) + 1px divider + 2px flex gap
            y += 19.;
        }
        if id == current {
            return Some(y);
        }
        y += 38.;
        prev = true;
    }
    None
}

/// Resting y coordinate at the bottom edge of the primary nav list (just below
/// the last item, toward the footer Settings button) so leaving/returning from
/// Settings glides smoothly from the bottom instead of flashing out of Home.
fn sidebar_pill_bottom_y() -> f32 {
    sidebar_pill_y(Page::Test).unwrap_or(0.) + 40.
}

#[cfg(not(target_os = "android"))]
fn sidebar_overlay(page: Signal<Page>, anim: SidebarAnim, inputs: Inputs) -> impl IntoElement {
    let small = anim.shown_small;
    let nav_items = {
        let pill = dynamic(move || {
            let current = page.get();
            let (ty, visible) = match sidebar_pill_y(current) {
                Some(y) => (y, 1_f32),
                None => (sidebar_pill_bottom_y(), 0_f32),
            };
            view()
                .key("sidebar-nav-pill")
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .right(px(0.))
                .h(px(38.))
                .rounded(px(SUBCARD_RADIUS))
                .bg(tone(0x1f3654, 0xd8e8ff))
                .border_1()
                .border_color(with_alpha(accent(), 36))
                .pointer_events(PointerEvents::None)
                .opacity(visible)
                .scale(if visible > 0. { 1. } else { 0.96 })
                .transition()
                .ease_spring(pill_spring())
                .translate_y(px(ty))
        });
        let rows = dynamic(move || {
            let _ = inputs.locale_rev.get();
            let current = page.get();
            let mut items = view().gap(px(2.));
            for (id, label) in pages() {
                if id == Page::Settings {
                    continue;
                }
                if id == Page::Links {
                    items = items.child(view().my_2().child(divider()));
                }
                items = items.child(nav_button_bare(
                    id,
                    label,
                    current == id,
                    small,
                    anim.label_opacity,
                    move || navigate(page, id),
                ));
            }
            items
        });
        view().child(pill).child(rows)
    };
    let footer_status = super::sidebar_status::sidebar_status_card(page, anim, inputs);
    let settings_item = {
        let pill = dynamic(move || {
            let active = page.get() == Page::Settings;
            view()
                .key("sidebar-settings-pill")
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .right(px(0.))
                .h(px(38.))
                .rounded(px(SUBCARD_RADIUS))
                .bg(tone(0x1f3654, 0xd8e8ff))
                .border_1()
                .border_color(with_alpha(accent(), 36))
                .pointer_events(PointerEvents::None)
                .opacity(if active { 1_f32 } else { 0_f32 })
                .scale(if active { 1. } else { 0.96 })
                .transition()
                .ease_spring(pill_spring())
        });
        let row = dynamic(move || {
            let _ = inputs.locale_rev.get();
            nav_button_bare(
                Page::Settings,
                t().pages.settings,
                page.get() == Page::Settings,
                small,
                anim.label_opacity,
                move || navigate(page, Page::Settings),
            )
        });
        view().child(pill).child(row)
    };
    // Rendered behind `pane_backdrop` with `position: absolute` so the curtain
    // smoothly glides over/away from the sidebar labels without tearing down or
    // rebuilding the sidebar tree on toggle.
    view()
        .absolute()
        .top_0()
        .bottom_0()
        .left_0()
        .overflow_hidden()
        .bg(rail())
        .child(
            view()
                .w(move || px(anim.rail_width.get()))
                .h_full()
                .px_3()
                .pt_2()
                .pb_3()
                .gap_3()
                .bg(rail())
                .child(
                    view()
                        .test_id("sidebar-brand")
                        .flex_row()
                        .items_center()
                        .pl(px(8.))
                        .gap(move || px(if small.get() { 0. } else { 8. }))
                        .h(px(44.))
                        .child(
                            view()
                                .w(px(28.))
                                .h(px(28.))
                                .items_center()
                                .justify_center()
                                .text_color(accent())
                                .child(
                                    image(icons::app_icon())
                                        .w(px(28.))
                                        .h(px(28.))
                                        .test_id("brand-logo"),
                                ),
                        )
                        .child(when(
                            move || !small.get(),
                            move || {
                                view()
                                    .overflow_hidden()
                                    .opacity(move || anim.label_opacity.get())
                                    .child(
                                        text("Clash Lite")
                                            .number_of_lines(1)
                                            .text_size(px(TEXT_PAGE))
                                            .font_weight(crate::ui::components::weight_bold())
                                            .text_color(ink()),
                                    )
                            },
                        )),
                )
                .child(scroll().flex_1().child(nav_items))
                .child(footer_status)
                .child(settings_item),
        )
}

pub(super) fn page_body(
    page: Signal<Page>,
    inputs: Inputs,
    sections: [Signal<Option<features::Tab>>; 2],
    rev: Signal<u64>,
) -> AnyElement {
    match page.get() {
        Page::Home => home(page, inputs).into_element(),
        Page::Proxy => proxies(inputs, page).into_element(),
        Page::Files => features::section(Page::Files, inputs, sections[0], move || {
            let content = files(inputs, sections[0]);
            #[cfg(target_os = "android")]
            let content = view()
                .gap_3()
                .when(session::status().library.cards.len() >= 2, |v| {
                    v.child(pages::library::header_controls(inputs, rev, sections[0]))
                })
                .child(content);
            content.into_element()
        }),
        Page::Links => {
            let content = links(inputs, page);
            #[cfg(target_os = "android")]
            let content = view()
                .flex_1()
                .min_h(px(0.))
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .items_center()
                        .justify_between()
                        .child(pages::links::live_status(inputs))
                        .child(pages::links::header_controls(inputs, rev)),
                )
                .child(content);
            content.into_element()
        }
        Page::Rules => rules(inputs, page).into_element(),
        Page::Logs => pages::logs::logs_with(inputs, rev).into_element(),
        Page::Test => tests(inputs, page).into_element(),
        Page::Settings => features::section(Page::Settings, inputs, sections[1], move || {
            settings(inputs, rev, sections[1]).into_element()
        }),
    }
}

/// Minimize, maximize and close for the title bar the app draws on Windows and Linux.
/// The platform runs each press, so close still only hides the window.
#[cfg(all(not(target_os = "macos"), not(target_os = "android")))]
fn window_buttons() -> impl IntoElement {
    use nsh_core::desktop::{WindowControl, WindowMode};
    let maximized = desktop::window_state().is_some_and(|s| s.mode == WindowMode::Maximized);
    let n = &t().nav;
    let mut row = view().flex_row().items_center().h_full().window_drag(false);
    for (control, label, icon) in [
        (WindowControl::Minimize, n.minimize, WIN_MINIMIZE),
        (
            WindowControl::Maximize,
            if maximized { n.restore } else { n.maximize },
            if maximized { WIN_RESTORE } else { WIN_MAXIMIZE },
        ),
        (WindowControl::Close, n.close, WIN_CLOSE),
    ] {
        let close = control == WindowControl::Close;
        let hover = if close { danger_fill() } else { hover_fill() };
        row = row.child(
            view()
                .window_control(control)
                .accessible(true)
                .label(label)
                .w(px(46.))
                .h_full()
                .items_center()
                .justify_center()
                .text_color(muted())
                .transition()
                .duration(MOTION_FAST)
                .hover(move |s| {
                    let s = s.bg(hover);
                    if close {
                        s.text_color(on_primary())
                    } else {
                        s.text_color(ink())
                    }
                })
                .child(
                    svg(nsh_core::element::ImageSrc::svg_markup(icon))
                        .w(px(14.))
                        .h(px(14.)),
                ),
        );
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[component]
    fn SidebarAnimProbe() -> impl IntoElement {
        // Verify easing curve endpoints and monotonic interior.
        assert_eq!(cubic_bezier(0.32, 0.1, 0.26, 1., 0.), 0.);
        assert_eq!(cubic_bezier(0.32, 0.1, 0.26, 1., 1.), 1.);
        let mid = cubic_bezier(0.32, 0.1, 0.26, 1., 0.5);
        assert!(mid > 0. && mid < 1.);

        let anim = SidebarAnim::new(false);
        assert_eq!(anim.rail_width.get_untracked(), SIDEBAR_WIDTH);

        // Collapse starts per-frame transition without snapping rail width
        // (unless the host prefers reduced motion).
        anim.set_small(true, true);
        assert!(anim.target_small.get_untracked());
        if reduce_motion() {
            assert!(!anim.animating.get_untracked());
            assert_eq!(anim.rail_width.get_untracked(), SIDEBAR_COLLAPSED_WIDTH);
            assert!(anim.shown_small.get_untracked());
        } else {
            assert!(anim.animating.get_untracked());
            assert_eq!(anim.rail_width.get_untracked(), SIDEBAR_WIDTH);
            assert!(!anim.shown_small.get_untracked());
        }
        let g1 = anim.generation.get_untracked();

        // Rapid expand back to the starting width on the same tick cancels the
        // collapse immediately without running a redundant animation loop.
        anim.set_small(false, true);
        assert!(!anim.target_small.get_untracked());
        assert!(!anim.shown_small.get_untracked());
        assert!(anim.generation.get_untracked() > g1);
        assert!(!anim.animating.get_untracked());
        assert_eq!(anim.rail_width.get_untracked(), SIDEBAR_WIDTH);

        // Immediate (non-animated) collapse updates rail width and labels at once.
        anim.set_small(true, false);
        assert!(anim.target_small.get_untracked());
        assert!(!anim.animating.get_untracked());
        assert_eq!(anim.rail_width.get_untracked(), SIDEBAR_COLLAPSED_WIDTH);
        assert_eq!(anim.label_opacity.get_untracked(), 0.);
        assert!(anim.shown_small.get_untracked());

        // Cached label opacity tracks the 86..=142 fade ramp and clamps cleanly.
        anim.set_rail_width(142.);
        assert_eq!(anim.label_opacity.get_untracked(), 1.);
        anim.set_rail_width(114.);
        assert!((anim.label_opacity.get_untracked() - 0.5).abs() < 1e-4);
        anim.set_rail_width(86.);
        assert_eq!(anim.label_opacity.get_untracked(), 0.);

        // Sub-pixel rail widths must not each wake rail-width subscribers:
        // a 0.25 DIP sweep over the 110 DIP range is 441 calls but should
        // publish at most ~220 distinct widths (0.5 DIP cache, endpoints exact).
        let mut published = 0usize;
        let mut prev = f32::NEG_INFINITY;
        let mut step = 0;
        while step <= 440 {
            anim.set_rail_width(66. + step as f32 * 0.25);
            let now = anim.rail_width.get_untracked();
            if now != prev {
                published += 1;
                prev = now;
            }
            step += 1;
        }
        assert_eq!(anim.rail_width.get_untracked(), SIDEBAR_WIDTH);
        assert!(
            published <= 221,
            "rail_width published {published} distinct values for 441 sweep calls (want <=221)"
        );
        eprintln!("sidebar rail_width sweep: 441 calls -> {published} published values");

        text("sidebar-anim-ok")
    }

    #[component]
    fn PageRevProbe() -> impl IntoElement {
        let mut inputs = Inputs::new();
        let page_s = signal(Page::Home);
        inputs.page = page_s;
        let page = page_s;
        let rev = signal(0u64);
        let collapsed = signal(false);
        let open = signal(true);
        let bump = move || rev.set(rev.get_untracked().wrapping_add(1));
        let bump_real = move || {
            let mut state = session::status().as_ref().clone();
            match page.get_untracked() {
                Page::Test => {
                    state.phase = Phase::Running;
                    state.network = clashlite::network::Mode::Tun;
                    state.http_port = if state.http_port.is_some() {
                        None
                    } else {
                        Some(7890)
                    };
                }
                Page::Files => {
                    state.library.cards.push(clashlite::subscriptions::Card {
                        draft: None,
                        missing_targets: vec![],
                        id: 991,
                        name: "revprobe-card".into(),
                        origin: "revprobe.yaml".into(),
                        local: None,
                        active: false,
                        updated: 0,
                        remote: false,
                        nodes: None,
                        usage: None,
                        routes: Default::default(),
                        interval: None,
                        via: Default::default(),
                        user_agent: None,
                        timeout_secs: None,
                    });
                }
                Page::Rules => {
                    state.library.cards.push(clashlite::subscriptions::Card {
                        draft: None,
                        missing_targets: vec!["revprobe-missing".into()],
                        id: 992,
                        name: "revprobe-rules".into(),
                        origin: "revprobe-rules.yaml".into(),
                        local: None,
                        active: true,
                        updated: 0,
                        remote: false,
                        nodes: None,
                        usage: None,
                        routes: Default::default(),
                        interval: None,
                        via: Default::default(),
                        user_agent: None,
                        timeout_secs: None,
                    });
                }
                _ => {
                    state.phase = Phase::Idle;
                    state.library.busy = !state.library.busy;
                }
            }
            session::note_status(state);
            bump();
        };
        let mut col = view()
            .flex_1()
            .child(shell(open, page, rev, collapsed, inputs))
            .child(
                button()
                    .test_id("bump-rev")
                    .on_press(bump)
                    .child(text("bump-rev")),
            )
            .child(
                button()
                    .test_id("real-rev")
                    .on_press(bump_real)
                    .child(text("real-rev")),
            );
        for (id, target) in [
            ("home", Page::Home),
            ("files", Page::Files),
            ("rules", Page::Rules),
            ("test", Page::Test),
        ] {
            col = col.child(
                button()
                    .test_id(&format!("goto-{id}"))
                    .on_press(move || page.set(target))
                    .child(text(format!("goto-{id}"))),
            );
        }
        col
    }

    #[test]
    fn narrowed_page_revs_ignore_unrelated_rev_but_follow_real_changes() {
        let _session = crate::ui::tests::preview_session();
        let original = session::status();
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<PageRevProbe>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_viewport(nsh_core::Size::new(px(1450.), px(840.)))
            .unwrap();
        let mut unrelated_mounts = 0u64;
        let mut real_mounts = 0u64;
        for (page_id, target, real_text) in [
            ("home-scroll", "goto-home", t().phase.processing.to_string()),
            ("files-scroll", "goto-files", "revprobe-card".to_string()),
            (
                "rules-scroll",
                "goto-rules",
                format!("{} revprobe-missing", t().subscription.missing_targets),
            ),
            (
                "test-scroll",
                "goto-test",
                t().probes.route_proxy.to_string(),
            ),
        ] {
            app.press(&format!("id:{target}")).unwrap();
            app.wait_for(&format!("id:{page_id}")).unwrap();
            let before = app.work_counts().unwrap();
            for _ in 0..3 {
                app.press("id:bump-rev").unwrap();
                app.wait_for(&format!("id:{page_id}")).unwrap();
            }
            let after_unrelated = app.work_counts().unwrap();
            let page_unrelated = after_unrelated.mount_items - before.mount_items;
            unrelated_mounts += page_unrelated;
            app.press("id:real-rev").unwrap();
            app.wait_for(&real_text).unwrap();
            let after_real = app.work_counts().unwrap();
            let page_real = after_real.mount_items - after_unrelated.mount_items;
            real_mounts += page_real;
            assert!(
                page_real > 0,
                "real change on {page_id} mounted {page_real} items (want >0)"
            );
            eprintln!(
                "page {page_id}: unrelated_3bumps mount_items={page_unrelated} layouts={} real mount_items={page_real} layouts={}",
                after_unrelated.layouts - before.layouts,
                after_real.layouts - after_unrelated.layouts,
            );
        }
        session::note_status(original.as_ref().clone());
        eprintln!("total unrelated mount_items={unrelated_mounts} real mount_items={real_mounts}");
        assert_eq!(
            unrelated_mounts, 0,
            "unrelated rev bumps mounted {unrelated_mounts} items on narrowed pages (want 0)"
        );
    }

    #[test]
    fn sidebar_anim_advances_to_completion_and_stops_on_cancellation() {
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<SidebarAnimProbe>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("sidebar-anim-ok").unwrap();
    }
}
