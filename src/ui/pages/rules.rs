use super::*;
mod smart;
fn route_is_site(manual: bool, android: bool, site: bool, name: &str) -> bool {
    if manual && !android {
        is_website(name)
    } else {
        site
    }
}

fn is_website(name: &str) -> bool {
    name == clashlite::routing::GITHUB
        || (!name.to_ascii_lowercase().ends_with(".exe")
            && clashlite::routing::domain(name).is_some())
}
impl Inputs {
    pub(super) fn edit_app(self, exe: &str) {
        self.manual_route.set(false);
        self.retarget.set(None);
        self.site.set(false);
        self.process.set(exe.to_owned());
        self.target.set(String::new());
        self.notice.set(String::new());
        self.route_open.set(true);
    }
    pub(super) fn edit_site(self, host: &str) {
        self.manual_route.set(false);
        self.retarget.set(None);
        self.site.set(true);
        self.process.set(host.to_owned());
        self.target.set(String::new());
        self.notice.set(String::new());
        self.route_open.set(true);
    }
}
fn app_name(app: &apps::Application) -> String {
    let label = app.label.trim();
    if label.is_empty()
        || label.eq_ignore_ascii_case(&app.exe)
        || app
            .exe
            .strip_suffix(".exe")
            .is_some_and(|stem| stem.eq_ignore_ascii_case(label))
    {
        app.exe.clone()
    } else {
        format!("{label}  {}", app.exe)
    }
}
fn app_mark(i: Inputs, exe: &str, path: &str) -> impl IntoElement {
    view()
        .w(px(20.))
        .h(px(20.))
        .flex_none()
        .items_center()
        .justify_center()
        .child(icons::mark(i, exe, path, "", 20.))
}
// The target is an assignment, not evidence of a routed connection.
// Android maps sockets to UIDs, which cannot distinguish sibling packages.
#[cfg(any(target_os = "android", test))]
fn route_warning(
    shared_uid: Option<bool>,
    enabled: bool,
    allowlist: bool,
    listed: bool,
) -> Option<&'static str> {
    let r = &t().rules;
    match shared_uid {
        Some(true) => Some(r.shared_uid),
        None => Some(r.package_unknown),
        Some(false) if enabled && allowlist != listed => Some(r.vpn_bypass),
        Some(false) => None,
    }
}

#[test]
fn android_assignment_cannot_claim_a_missing_shared_or_excluded_package() {
    let r = &t().rules;
    for allowlist in [false, true] {
        for listed in [false, true] {
            assert_eq!(
                route_warning(None, true, allowlist, listed),
                Some(r.package_unknown)
            );
            assert_eq!(
                route_warning(Some(true), true, allowlist, listed),
                Some(r.shared_uid)
            );
            assert_eq!(
                route_warning(Some(false), true, allowlist, listed),
                (allowlist != listed).then_some(r.vpn_bypass)
            );
            assert_eq!(route_warning(Some(false), false, allowlist, listed), None);
        }
    }
}

fn app_row(i: Inputs, app: &apps::Application) -> impl IntoElement {
    let exe = app.exe.clone();
    let label = app_name(app);
    #[cfg(target_os = "android")]
    let label = if app.shared_uid == Some(true) {
        format!("{} · {label}", t().rules.shared_uid)
    } else {
        label
    };
    view()
        .flex_row()
        .gap_2()
        .py(px(6.))
        .items_center()
        .child(app_mark(i, &exe, &app.shortcut))
        .child(text(label).min_w(px(0.)).flex_1().number_of_lines(2))
        .when(!cfg!(target_os = "android"), |v| {
            v.child(status_badge(
                if app.running {
                    t().rules.running
                } else {
                    t().rules.installed
                }
                .into(),
                if app.running { accent() } else { muted() },
                app.running,
            ))
        })
        .child(compact(t().rules.set_route, true, move || {
            i.edit_app(&exe);
            i.site.set(false);
            i.target.set(String::new());
        }))
}
struct SiteCorrection {
    host: String,
    package: String,
    target: String,
}

/// A site that happens to be a package still requires explicit confirmation.
/// Capture its old target so a stale editor cannot overwrite a newer decision.
fn site_correction(
    routes: &clashlite::routing::Routes,
    catalog: &[apps::Application],
    host: &str,
) -> Option<SiteCorrection> {
    let target = routes.sites.get(host)?;
    if routes
        .apps
        .keys()
        .any(|name| name.eq_ignore_ascii_case(host))
    {
        return None;
    }
    let mut matches = catalog
        .iter()
        .filter(|app| app.exe.eq_ignore_ascii_case(host));
    let package = &matches.next()?.exe;
    matches.next().is_none().then(|| SiteCorrection {
        host: host.to_owned(),
        package: package.clone(),
        target: target.clone(),
    })
}

fn correction_prompt(
    id: u64,
    candidate: SiteCorrection,
    ready: bool,
    confirm: impl Fn(Operation) + 'static,
) -> impl IntoElement {
    let r = &t().rules;
    let SiteCorrection {
        host,
        package,
        target,
    } = candidate;
    view()
        .gap_2()
        .child(subtle(r.convert_hint))
        .child(subtle(format!("{package} → {target}")))
        .child(action(r.convert_confirm, ready, move || {
            confirm(Operation::ConvertSiteToApp {
                id,
                host: host.clone(),
                package: package.clone(),
                expected_target: target.clone(),
            });
        }))
}

fn save(op: Operation) {
    session::send(Message::Subscription(op));
}
// The catalog is independent of subscription rules. Only explicit assignments
// move an application out of the local picker.
fn local_apps(
    catalog: &[apps::Application],
    routes: &clashlite::routing::Routes,
    query: &str,
) -> Vec<usize> {
    let mut assigned: std::collections::HashSet<_> = routes
        .apps
        .keys()
        .map(|name| name.to_lowercase())
        .chain(
            routes
                .overrides
                .iter()
                .filter_map(|(rule, _)| rule.process().map(str::to_lowercase)),
        )
        .collect();
    catalog
        .iter()
        .enumerate()
        .filter_map(|(idx, app)| {
            (app.search.contains(query) && assigned.insert(app.exe.to_lowercase())).then_some(idx)
        })
        .collect()
}

fn matches_filter(filter: usize, assigned: bool, running: Option<bool>) -> bool {
    match filter {
        1 => assigned,
        2 => !assigned,
        3 => running == Some(true),
        4 => running == Some(false),
        _ => true,
    }
}

const CROSSROADS_W: f32 = 332.;
const CROSSROADS_H: f32 = 168.;
const SCARF_MOTION_MS: f32 = 450.;

fn crossroads_palette(
    is_dark: bool,
) -> (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    if is_dark {
        (
            "#16171a", "#293544", "#324563", "#526d94", "#9dbde7", "#e2edff", "#498ff6",
        )
    } else {
        (
            "#f7f8fa", "#e0ebfb", "#cbdef9", "#abc9f5", "#243d64", "#ffffff", "#2376eb",
        )
    }
}

/// Crossroads empty-state backdrop, signposts, and Clash cat (excluding the
/// animated scarf tail and collar overlay so the tail can flutter smoothly).
fn crossroads_scene_svg(is_dark: bool) -> String {
    let (surface, far, near, sky, pen, snow, cobalt) = crossroads_palette(is_dark);
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 340 172" fill="none" stroke-linecap="round" stroke-linejoin="round">
<defs>
<linearGradient id="fade"><stop stop-color="white" stop-opacity="0"/><stop offset=".21" stop-color="white"/><stop offset=".79" stop-color="white"/><stop offset="1" stop-color="white" stop-opacity="0"/></linearGradient>
<mask id="vista"><path fill="url(#fade)" d="M0 0h340v180H0z"/></mask>
<path id="pine" d="M0 0l-5 12h2l-5 9h5l-7 10h20L4 21h4l-5-9h2z"/>
<path id="grass" d="M0 0l-3-4m6 3 1-6m2 7 3-3"/>
</defs>
<g mask="url(#vista)">
<circle cx="102" cy="61" r="23" fill="{far}"/>
<path d="M36 57h28q1-7 9-6 9-16 20 1 8-1 10 5h11" fill="{surface}" stroke="{near}" stroke-width="1.1"/>
<path d="M241 49h13q6-12 14-3 6-2 9 3h24M277 55h11M73 63h14" stroke="{near}" stroke-width="1.4"/>
<path d="M0 97Q32 94 65 78L83 83 113 60Q116 57 120 60L148 80 161 73 193 89 246 65 287 85 308 76 340 85V117H0" fill="{far}"/>
<path d="M93 75l21-16q2-2 6 1l15 11-13-5 4 6-12-7-8 7 2-5Z" fill="{surface}"/>
<path d="M0 89Q46 80 117 94T230 90Q269 71 340 87v30H0" fill="{near}"/>
<g fill="{sky}">
<use href="#pine" transform="translate(65 78) scale(.68)"/><use href="#pine" transform="translate(79 68) scale(1.05)"/><use href="#pine" transform="translate(94 84) scale(.61)"/>
<use href="#pine" transform="translate(260 73) scale(.76)"/><use href="#pine" transform="translate(273 65) scale(1.1)"/><use href="#pine" transform="translate(289 76) scale(.8)"/>
</g>
<path d="M0 100Q63 91 154 106Q244 95 340 92V170H0" fill="{surface}"/>
<path d="M0 100Q63 91 154 106M185 103Q244 95 340 92" stroke="{sky}" stroke-width="1.3"/>
<path d="M89 101Q24 104 94 116Q127 122 86 157Q158 125 104 115Q43 104 89 101M266 99Q315 103 254 113Q195 124 248 155Q178 126 241 112Q299 102 266 99" fill="{far}"/>
<path d="M82 102Q53 105 101 112T112 139M267 101Q286 103 240 110T206 132" stroke="{near}" stroke-width="1.3"/>
</g>
<g stroke="{sky}" stroke-width="1.4"><use href="#grass" x="110" y="109"/><use href="#grass" x="73" y="131"/><use href="#grass" x="268" y="125"/><use href="#grass" x="200" y="145"/><path d="M47 124h11m33 0h7m159 10h13m-157 14h11m81-36h9"/></g>
<path d="M124 34q5-1 8 4 0-5 6-7M146 22q4 0 5 3 1-4 4-4" stroke="{pen}" stroke-width="1.45"/>
<ellipse cx="193" cy="117" rx="18" ry="2.6" fill="{near}"/>
<path d="M188 23q0-4 3-4t3 4l-1 94h-5z" fill="{pen}"/>
<g transform="rotate(-5 191 40)">
<path d="M166 29h58l12 10-12 10h-58q-2 0-2-2V31q0-2 2-2" fill="{cobalt}"/>
<path d="M176 39h42m-5-5 6 5-6 5" stroke="white" stroke-width="2.1"/>
</g>
<g transform="rotate(5 191 64)">
<path d="M154 54h57v19h-57l-12-9.5Z" fill="{snow}" stroke="{pen}" stroke-width="1.65"/>
<path d="M199 63.5h-40m5-4.5-6 4.5 6 4.5" stroke="#304b76" stroke-width="2"/>
</g>
<ellipse cx="156" cy="144" rx="36" ry="4" fill="{near}"/>
<g stroke="#243d64" stroke-width="1.8" fill="{snow}">
<path d="M156 137c-14 8-20-7-29-5s-5 10 0 7c7-3 14 13 32 3Z"/>
<path d="M150 108q-2 9-9 20-5 12 5 15 13 3 25 0 8-2 4-14l-8-21Z"/>
<path d="M149 113q-14-6-10-18l1-15q0-2 2-1l11 7q6-1 12 0l10-7q2-1 2 1l1 15q4 12-10 18Z"/>
</g>
<path d="M153 114q-2 7-6 14t1 13h-2q-8-3-3-13l8-15Z" fill="#c6dcfa"/>
<path d="M145 85v6l5-3zm28 0v6l-5-3z" fill="#a3c5f5"/>
</svg>"##
    )
}

/// Animated scarf tail pivoted around (163, 112) in the 340x172 viewBox.
fn crossroads_scarf_tail_svg(is_dark: bool) -> String {
    let (_, _, _, _, _, _, cobalt) = crossroads_palette(is_dark);
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 340 172" fill="none">
<path d="M163 111c13-4 15 10 32 3l-4 6 6 3c-18 6-21-8-34-7Z" fill="{cobalt}"/>
</svg>"##
    )
}

/// Scarf collar and cat whiskers layered above the rotating scarf tail.
fn crossroads_collar_svg(is_dark: bool) -> String {
    let (_, _, _, _, pen, _, cobalt) = crossroads_palette(is_dark);
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 340 172" fill="none" stroke-linecap="round" stroke-linejoin="round">
<path d="M147 109q11 4 23 0 5 2 0 7-11 4-23-1-3-3 0-6Z" fill="{cobalt}"/>
<path d="M137 100l-6-2m6 5h-7m49-3 5-2m-5 5h5" stroke="{pen}" stroke-width="1.3"/>
</svg>"##
    )
}

fn no_subscription(page: Signal<Page>) -> impl IntoElement {
    let r = &t().rules;
    let scarf_origin = nsh_core::TransformOrigin {
        x: nsh_core::geometry::DefiniteLength::Fraction(nsh_core::geometry::Percentage(
            163. / 340.,
        )),
        y: nsh_core::geometry::DefiniteLength::Fraction(nsh_core::geometry::Percentage(
            112. / 172.,
        )),
        z: nsh_core::Points::ZERO,
    };
    let illustration = dynamic(move || {
        let is_dark = dark();
        let scene = crossroads_scene_svg(is_dark);
        let scarf = crossroads_scarf_tail_svg(is_dark);
        let collar = crossroads_collar_svg(is_dark);
        view()
            .w(px(CROSSROADS_W))
            .h(px(CROSSROADS_H))
            .child(
                svg(nsh_core::element::ImageSrc::svg_markup(&scene))
                    .w(px(CROSSROADS_W))
                    .h(px(CROSSROADS_H)),
            )
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .transform_origin(scarf_origin)
                    .transition_transform()
                    .duration(SCARF_MOTION_MS)
                    .when(!reduce_motion(), |v| {
                        v.group_hover(|s| s.rotate(nsh_core::geometry::deg(10.)))
                    })
                    .child(
                        svg(nsh_core::element::ImageSrc::svg_markup(&scarf))
                            .w(px(CROSSROADS_W))
                            .h(px(CROSSROADS_H)),
                    ),
            )
            .child(
                view().absolute().inset_0().child(
                    svg(nsh_core::element::ImageSrc::svg_markup(&collar))
                        .w(px(CROSSROADS_W))
                        .h(px(CROSSROADS_H)),
                ),
            )
    });
    view()
        .test_id("rules-empty-state")
        .w_full()
        .items_center()
        .justify_center()
        .pt(px(72.))
        .pb(px(48.))
        .child(
            view()
                .group()
                .items_center()
                .child(illustration)
                .child(
                    text(r.empty_title)
                        .mt(px(20.))
                        .text_size(px(TEXT_TITLE))
                        .font_weight(crate::ui::components::weight_semibold())
                        .text_color(ink()),
                )
                .child(
                    text(r.empty)
                        .mt(px(8.))
                        .px_3()
                        .text_center()
                        .text_size(px(TEXT_SMALL))
                        .text_color(muted()),
                )
                .child(
                    button()
                        .test_id("rules-empty-import")
                        .mt(px(12.))
                        .px_3()
                        .py_2()
                        .rounded(px(CONTROL_RADIUS))
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .cursor_pointer()
                        .transition()
                        .duration(MOTION_FAST)
                        .hover(|s| s.bg(with_alpha(accent(), 16)))
                        .active(|s| s.opacity(PRESSED_OPACITY).scale(PRESSED_SCALE))
                        .on_press(move || navigate(page, Page::Files))
                        .child(
                            text(t().common.import_subscription)
                                .text_size(px(TEXT_SMALL))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(accent()),
                        )
                        .child(
                            view()
                                .transition_transform()
                                .duration(MOTION_FAST)
                                .group_hover(|s| s.translate_x(px(4.)))
                                .child(symbol(ARROW_RIGHT, 15., accent())),
                        ),
                ),
        )
}

pub(in crate::ui) fn rules(i: Inputs, page: Signal<Page>) -> impl IntoElement {
    let s = session::status();
    let f = i.rules;
    let mut out = view().gap_4();
    let Some(profile) = s.library.cards.iter().find(|v| v.active) else {
        return out.child(no_subscription(page));
    };
    let id = profile.id;
    let missing = profile.missing_targets.clone();
    if !missing.is_empty() {
        let mut names = missing
            .iter()
            .take(5)
            .map(|name| {
                let mut chars = name.chars();
                let mut label: String = chars.by_ref().take(32).collect();
                if chars.next().is_some() {
                    label.push('…');
                }
                label
            })
            .collect::<Vec<_>>()
            .join(", ");
        if missing.len() > 5 {
            names.push_str(" …");
        }
        out = out.child(warning(format!(
            "{} {}",
            t().subscription.missing_targets,
            names
        )));
    }
    let ready = !s.library.busy;
    let shown = i.rules_view.get();
    let tabs = view().flex_row().child(page_tabs(
        i,
        "rules-tabs",
        [
            (0, t().rules.title),
            (1, t().custom.rules_title),
            (2, t().custom.sets_title),
            (3, t().smart.title),
        ]
        .into_iter()
        .map(|(k, label)| SegmentSpec::new(label, k == shown, true, move || i.rules_view.set(k)))
        .collect(),
    ));
    match shown {
        1 => {
            return view().gap_4().child(tabs).child(
                out.child(custom::match_tester_card(i, &profile.routes))
                    .child(custom::rules_card(i, ready)),
            );
        }
        2 => {
            return view()
                .gap_4()
                .child(tabs)
                .child(out.child(custom::sets_card(i, ready)));
        }
        3 => {
            return view()
                .gap_4()
                .child(tabs)
                .child(out.child(smart::panel(i, profile, ready)));
        }
        _ => {}
    }
    let site = i.site.get();
    let routes = profile.routes.clone();
    let r = &t().rules;
    let mut choices = vec![nsh_base::SelectItem::new("DIRECT", r.direct)];
    if i.route_open.get() {
        let mut seen = std::collections::HashSet::new();
        for (name, group) in session::route_targets().iter() {
            if seen.insert(name.clone()) {
                let t = clashlite::i18n::t();
                choices.push(nsh_base::SelectItem::new(name.clone(), name.clone()).group(
                    if *group {
                        t.targets.group
                    } else {
                        t.targets.node
                    },
                ));
            }
        }
        for g in &profile.routes.groups {
            if seen.insert(g.name.clone()) {
                choices.push(
                    nsh_base::SelectItem::new(g.name.clone(), g.name.clone())
                        .group(clashlite::i18n::t().targets.group),
                );
            }
        }
        for ch in &profile.routes.chains {
            if seen.insert(ch.name.clone()) {
                choices.push(
                    nsh_base::SelectItem::new(ch.name.clone(), ch.name.clone())
                        .group(clashlite::i18n::t().targets.node),
                );
            }
        }
    }
    let targets = dropdown(move || match i.target.get().as_str() {
        "" => r.choose_target.into(),
        "DIRECT" => r.direct.into(),
        name => name.to_owned(),
    })
    .items(choices)
    .searchable(true)
    .placeholder(r.choose_target)
    .search_placeholder(r.search_targets)
    .accessibility_label(r.target)
    .flex_1()
    .h(px(BTN_H))
    .rounded(px(CONTROL_RADIUS))
    .value(move || {
        let target = i.target.get();
        (!target.is_empty()).then(|| SharedString::from(target))
    })
    .on_change(move |v: &Option<SharedString>| {
        i.target.set(v.as_deref().unwrap_or_default().to_string())
    });
    let editing = i.retarget.get();
    let wide = i.rules_wide.get();
    let mut parents = view().flex_row().items_center().flex_wrap().gap_2();
    if i.route_open.get()
        && editing.is_none()
        && !site
        && let Some(app) = i
            .catalog
            .get()
            .iter()
            .find(|a| a.exe.eq_ignore_ascii_case(&i.process.get()))
        && !app.parents.is_empty()
    {
        parents = parents.child(subtle(r.parents));
        for parent in &app.parents {
            let exe = parent.clone();
            parents = parents.child(action(parent, ready, move || i.edit_app(&exe)));
        }
    }
    let correction =
        if cfg!(target_os = "android") && site && !i.manual_route.get() && i.route_open.get() {
            site_correction(&routes, &i.catalog.get(), &i.process.get())
        } else {
            None
        };
    let editor = view()
        .gap_3()
        .when_some(editing.clone(), |v, rule| {
            v.child(title(r.retarget_title)).child(subtle(rule.line))
        })
        .when(editing.is_none(), |v| v.child(title(r.editor_title)))
        .when(cfg!(target_os = "android") && i.manual_route.get(), |v| {
            v.child(sliding_segmented(
                "android-rule-type",
                vec![
                    SegmentSpec::new(r.kind_app, !site, ready, move || i.site.set(false)),
                    SegmentSpec::new(r.kind_site, site, ready, move || i.site.set(true)),
                ],
            ))
        })
        .child(
            view()
                .when(cfg!(target_os = "android"), |v| {
                    v.w_full().flex_col().items_stretch()
                })
                .when(!cfg!(target_os = "android"), |v| {
                    v.flex_row().items_center().flex_wrap()
                })
                .gap_2()
                .when(editing.is_none(), |v| {
                    let process_shake = feedback::field_shake_motion(i.feedback, "rules-process");
                    v.child(
                        view()
                            .when(cfg!(target_os = "android"), |v| v.w_full().flex_row())
                            .bind_motion(&process_shake)
                            .child(field(
                                i.process,
                                if i.manual_route.get() && !cfg!(target_os = "android") {
                                    r.process_or_site
                                } else if site {
                                    r.site
                                } else if cfg!(target_os = "android") {
                                    r.package_name
                                } else {
                                    r.process
                                },
                            )),
                    )
                })
                .child(if cfg!(target_os = "android") {
                    view()
                        .w_full()
                        .flex_row()
                        .min_w(px(0.))
                        .h(px(BTN_H))
                        .child(targets)
                        .into_element()
                } else {
                    targets.into_element()
                })
                .child(primary_action(r.save, ready, move || {
                    let mut name = i.process.get_untracked().trim().to_string();
                    let target = i.target.get_untracked().trim().to_string();
                    if let Some(rule) = i.retarget.get_untracked() {
                        if rule.retarget(&target).is_none() || target.is_empty() {
                            i.notify_warn(r.invalid_target);
                            i.notice.set(r.invalid_target.into());
                            return;
                        }
                        save(Operation::Retarget {
                            id,
                            rule,
                            target: Some(target),
                        });
                        i.route_open.set(false);
                        i.retarget.set(None);
                        return;
                    }
                    if name.is_empty() || target.is_empty() {
                        i.notify_field_warn("rules-process", r.missing_fields, true);
                        i.notice.set(r.missing_fields.into());
                        return;
                    }
                    let site = route_is_site(
                        i.manual_route.get_untracked(),
                        cfg!(target_os = "android"),
                        i.site.get_untracked(),
                        &name,
                    );
                    if !site && clashlite::routing::validate_process(&name).is_err() {
                        i.notify_field_warn("rules-process", r.invalid_process, true);
                        i.notice.set(r.invalid_process.into());
                        return;
                    }
                    if site && name != clashlite::routing::GITHUB {
                        let Some(host) = clashlite::routing::domain(&name) else {
                            i.notify_field_warn("rules-process", r.invalid_domain, true);
                            i.notice.set(r.invalid_domain.into());
                            return;
                        };
                        name = host;
                    }
                    i.clear_field_warn("rules-process");
                    i.notice.set(String::new());
                    i.route_open.set(false);
                    save(if site {
                        Operation::Site {
                            id,
                            host: name,
                            target: Some(target),
                        }
                    } else {
                        Operation::Route {
                            id,
                            process: name,
                            target: Some(target),
                        }
                    });
                })),
        )
        .when_some(correction, |v, candidate| {
            v.child(correction_prompt(id, candidate, ready, move |op| {
                save(op);
                i.route_open.set(false);
            }))
        })
        .child(parents)
        .child(subtle(
            if cfg!(target_os = "android") && !site && editing.is_none() {
                r.package_pending
            } else if s.phase == Phase::Running {
                r.hint_running
            } else {
                r.hint_idle
            },
        ))
        .when(!i.notice.get().is_empty(), |v| {
            v.child(warning(i.notice.get()))
        });
    let mut editor = Some(editor);
    let header = view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(title(r.title))
        .child(
            add_button(ready, move || {
                let q = f.query.get_untracked();
                i.edit_app(q.trim());
                i.manual_route.set(true);
            })
            .test_id("add-route")
            .accessibility_label(r.add),
        );
    let labels = [
        t().common.all,
        r.assigned,
        r.unset,
        r.running,
        r.not_running,
    ];
    let count = if cfg!(target_os = "android") {
        3
    } else {
        labels.len()
    };
    let filter = f.tab.get().min(count - 1);
    let filters = view()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_wrap()
        .child(f.search(r.search))
        .child(
            dropdown(move || labels[filter].to_owned())
                .items(
                    labels[..count]
                        .iter()
                        .map(|label| nsh_base::SelectItem::new(*label, *label))
                        .collect::<Vec<_>>(),
                )
                .value(Some(SharedString::from(labels[filter])))
                .w(px(124.))
                .on_change(move |v: &Option<SharedString>| {
                    if let Some(k) = labels[..count]
                        .iter()
                        .position(|l| Some(*l) == v.as_deref())
                    {
                        f.page.set(0);
                        f.tab.set(k);
                    }
                }),
        )
        .child(compact(
            if i.scanning.get() {
                t().common.loading
            } else {
                t().common.refresh
            },
            !i.scanning.get(),
            move || {
                i.scan_apps();
                session::send(Message::ReadRules);
            },
        ))
        .when(!cfg!(target_os = "android"), |v| {
            v.child(compact(r.pick_app, ready, move || {
                run_task(i.owner, async move {
                    if let Ok(Some(path)) =
                        crate::ui::platform_io::open_file(Some(r.pick_app_title)).await
                        && let Some(name) = path.file_name().and_then(|s| s.to_str())
                    {
                        i.edit_app(name);
                    }
                });
            }))
        });
    out = out
        .p_5()
        .rounded(px(CARD_RADIUS))
        .bg(surface())
        .border_1()
        .border_color(edge())
        .gap_3()
        .child(header)
        .when(
            s.phase == Phase::Running && s.mode != clashlite::proxy::ProxyMode::Rule,
            |v| {
                v.child(
                    view()
                        .flex_row()
                        .gap_2()
                        .items_center()
                        .child(warning(r.rule_mode_only))
                        .child(action(r.switch_rule_mode, ready, || {
                            session::send(Message::Proxy(clashlite::proxy::Request::Mode(
                                clashlite::proxy::ProxyMode::Rule,
                            )))
                        })),
                )
            },
        )
        .child(filters)
        .when_some(session::error(), |v, e| v.child(warning(e)))
        .when(!wide && i.route_open.get(), |v| {
            let close = move || i.route_open.set(false);
            v.child(popup(
                view()
                    .gap_3()
                    .child(modal_header_close(r.title, close))
                    .child(editor.take().unwrap_or_else(view)),
                close,
            ))
        });
    let list = out.child(dynamic(move || {
        let q = f.query.get().trim().to_lowercase();
        let mut list = view();
        let catalog = i.catalog.get();
        #[cfg(target_os = "android")]
        let catalog = apps::with_exact_package(catalog, f.query.get_untracked().trim());
        let by_name: std::collections::HashMap<_, _> =
            catalog.iter().map(|a| (a.exe.to_lowercase(), a)).collect();
        let lookup = |name: &str| {
            let key = name
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(name)
                .to_lowercase();
            by_name
                .get(&key)
                .or_else(|| by_name.get(&format!("{key}.exe")))
                .copied()
        };
        let limit = (f.page.get() + 1) * 20;
        let mut rows = Vec::new();
        for (site, map) in [(false, &routes.apps), (true, &routes.sites)] {
            for (name, dest) in map {
                let kind = if site { r.kind_site } else { r.kind_app };
                let app = if site { None } else { lookup(name) };
                if matches_filter(filter, true, app.map(|a| a.running))
                    && (q.is_empty()
                        || format!("{kind} {name} {dest}").to_lowercase().contains(&q)
                        || app.is_some_and(|a| a.search.contains(&q)))
                {
                    rows.push((site, name.as_str(), dest, None));
                }
            }
        }
        for (rule, dest) in &routes.overrides {
            let app = rule.process().and_then(lookup);
            if matches_filter(filter, true, app.map(|a| a.running))
                && (q.is_empty()
                    || format!("{} {dest}", rule.line).to_lowercase().contains(&q)
                    || app.is_some_and(|a| a.search.contains(&q)))
            {
                rows.push((false, rule.process().unwrap_or_default(), dest, Some(rule)));
            }
        }
        let mut apps = local_apps(&catalog, &routes, &q);
        apps.retain(|&idx| matches_filter(filter, false, Some(catalog[idx].running)));
        let total = apps.len();
        let list_empty = rows.is_empty();
        if !list_empty {
            list = list.child(subtle(r.assigned));
        }
        #[cfg(target_os = "android")]
        let vpn = i.android_vpn.get();
        for (website, key, dest, rule) in rows {
            #[cfg(target_os = "android")]
            let warning = if website || key.is_empty() {
                None
            } else {
                let shared = lookup(key)
                    .filter(|app| app.exe == key)
                    .and_then(|app| app.shared_uid);
                route_warning(
                    shared,
                    vpn.per_app_enable,
                    vpn.per_app_whitelist,
                    vpn.per_app_packages
                        .binary_search_by(|name| name.as_str().cmp(key))
                        .is_ok(),
                )
            };
            #[cfg(not(target_os = "android"))]
            let warning: Option<&str> = None;
            let exe = key.rsplit(['/', '\\']).next().unwrap_or(key);
            let path = if key != exe {
                key
            } else {
                lookup(exe).map_or("", |a| a.shortcut.as_str())
            };
            let arrow = || symbol(ARROW_RIGHT, 14., muted());
            let name_text = |v: &str| {
                text(v.to_owned())
                    .number_of_lines(if cfg!(target_os = "android") { 2 } else { 1 })
                    .flex_shrink(1.)
                    .text_size(px(TEXT_SMALL))
            };
            let mut content = view()
                .flex_row()
                .when(!cfg!(target_os = "android"), |v| v.flex_1())
                .when(cfg!(target_os = "android"), |v| v.w_full())
                .min_w(px(0.))
                .items_center()
                .gap_2();
            if let Some(rule) = rule {
                let mut parts = rule.line.split(',').map(str::trim);
                let kind = parts.next().unwrap_or_default();
                content = content
                    .child(tag(kind, muted()))
                    .when(rule.process().is_some(), |v| {
                        v.child(app_mark(i, exe, path))
                    });
                if !matches!(kind.to_ascii_uppercase().as_str(), "MATCH" | "FINAL") {
                    content = content.child(name_text(parts.next().unwrap_or_default()));
                }
            } else {
                content = content
                    .child(tag(if website { r.kind_site } else { r.kind_app }, muted()))
                    .when(!website, |v| v.child(app_mark(i, exe, path)))
                    .child(name_text(key));
            }
            content = content.child(arrow()).child(tag(
                dest.clone(),
                if missing.contains(dest) {
                    danger_color()
                } else if warning.is_some() {
                    muted()
                } else {
                    accent()
                },
            ));
            let mut actions = view().flex_row().items_center().gap_2().justify_end();
            let dest = dest.clone();
            if let Some(rule) = rule {
                let edit = rule.clone();
                let restore = rule.clone();
                actions = actions
                    .child(compact(r.retarget, ready, move || {
                        i.edit_app("");
                        i.target.set(dest.clone());
                        i.retarget.set(Some(edit.clone()));
                    }))
                    .child(compact(t().common.restore, ready, move || {
                        save(Operation::Retarget {
                            id,
                            rule: restore.clone(),
                            target: None,
                        })
                    }));
            } else {
                let name = key.to_owned();
                let key = name.clone();
                actions = actions
                    .child(compact(t().common.edit, ready, move || {
                        #[cfg(target_os = "android")]
                        if website {
                            // An old site can be a package hidden from the bulk catalog.
                            let catalog = i.catalog.get_untracked();
                            let updated = apps::with_exact_package(catalog.clone(), &key);
                            if !std::rc::Rc::ptr_eq(&catalog, &updated) {
                                i.catalog.set(updated);
                            }
                        }
                        i.edit_app(&key);
                        i.site.set(website);
                        i.target.set(dest.clone());
                    }))
                    .child(compact(t().common.remove, ready, move || {
                        save(if website {
                            Operation::Site {
                                id,
                                host: name.clone(),
                                target: None,
                            }
                        } else {
                            Operation::Route {
                                id,
                                process: name.clone(),
                                target: None,
                            }
                        })
                    }));
            }
            let row = view()
                .gap_2()
                .py(px(6.))
                .when(cfg!(target_os = "android"), |v| v.flex_col().w_full())
                .when(!cfg!(target_os = "android"), |v| {
                    v.flex_row().items_center()
                })
                .child(content)
                .when_some(warning, |v, reason| v.child(subtle(reason)))
                .child(actions);
            list = list.child(divider()).child(row);
        }
        if total > 0 {
            list = list.child(view().py(px(8.)).child(subtle(r.local_apps)));
            // Share the catalog with virtual rows. Only the filtered order changes.
            apps.truncate(limit);
            let indices = std::rc::Rc::new(apps);
            let row_indices = indices.clone();
            let row_catalog = catalog.clone();
            list = list.child(
                nsh_core::element::list(indices.len(), move |at| {
                    let indices = row_indices.clone();
                    let catalog = row_catalog.clone();
                    dynamic(move || {
                        let Some(&idx) = indices.get(at.index()) else {
                            return view();
                        };
                        view().child(divider()).child(app_row(i, &catalog[idx]))
                    })
                })
                .key_at(move |idx| indices.get(idx).map(|&n| catalog[n].exe.clone()))
                .viewport(nsh_core::ListViewport::Parent)
                .estimated_item_size(px(45.))
                .w_full(),
            );
        }
        list.when(total == 0 && list_empty, |v| {
            v.child(
                view()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .py(px(12.))
                    .child(subtle(t().common.no_records)),
            )
        })
        .when(total > limit, |v| {
            v.child(
                view()
                    .flex_row()
                    .justify_between()
                    .items_center()
                    .child(subtle(t().common.showing(limit, total)))
                    .child(compact(t().common.show_more, true, move || {
                        f.page.set(f.page.get_untracked() + 1)
                    })),
            )
        })
    }));
    if !wide {
        return view().gap_4().child(tabs).child(list);
    }
    // Wide windows edit beside the list instead of covering it with a dialog.
    let side = if i.route_open.get() {
        card(
            editor
                .unwrap_or_else(view)
                .child(compact(t().common.cancel, true, move || {
                    i.route_open.set(false)
                })),
        )
    } else {
        card(
            view()
                .gap_3()
                .child(title(r.editor_title))
                .child(subtle(if s.phase == Phase::Running {
                    r.hint_running
                } else {
                    r.hint_idle
                }))
                .child(primary_action(r.add, ready, move || {
                    let q = f.query.get_untracked();
                    i.edit_app(q.trim());
                    i.manual_route.set(true);
                })),
        )
    };
    view().gap_4().child(tabs).child(
        view()
            .flex_row()
            .items_start()
            .gap_4()
            .child(list.flex_1())
            .child(view().w(px(340.)).child(side)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossroads_empty_illustration_renders_in_light_and_dark() {
        for is_dark in [false, true] {
            for markup in [
                crossroads_scene_svg(is_dark),
                crossroads_scarf_tail_svg(is_dark),
                crossroads_collar_svg(is_dark),
            ] {
                assert!(
                    nsh_core::svg::drawing(&markup).is_ok(),
                    "crossroads SVG failed to parse (dark={is_dark})"
                );
            }
        }
    }

    fn legacy_site_case() -> (clashlite::routing::Routes, Vec<apps::Application>) {
        let mut routes = clashlite::routing::Routes::default();
        routes.sites.insert("com.xingin.xhs".into(), "QA-JP".into());
        routes.sites.insert("example.org".into(), "DIRECT".into());
        (
            routes,
            vec![apps::Application {
                exe: "com.xingin.xhs".into(),
                label: "QA".into(),
                parents: vec![],
                shortcut: String::new(),
                running: false,
                shared_uid: None,
                search: String::new(),
            }],
        )
    }

    #[component]
    fn CorrectionPreview() -> impl IntoElement {
        let (routes, installed) = legacy_site_case();
        let prompt = site_correction(&routes, &installed, "com.xingin.xhs").unwrap();
        let applied = signal(false);
        view()
            .size_full()
            .child(correction_prompt(7, prompt, true, move |op| {
                let Operation::ConvertSiteToApp {
                    id,
                    host,
                    package,
                    expected_target,
                } = op
                else {
                    panic!("unexpected action")
                };
                assert_eq!(id, 7);
                assert_eq!(host, "com.xingin.xhs");
                assert_eq!(package, host);
                assert_eq!(expected_target, "QA-JP");
                applied.set(true);
            }))
            .child(dynamic(move || {
                text(if applied.get() {
                    "confirmed"
                } else {
                    "pending"
                })
            }))
    }

    #[test]
    fn mobile_legacy_site_conversion_requires_unambiguous_confirmation() {
        let _guard = crate::ui::tests::preview_session();
        let (mut routes, mut installed) = legacy_site_case();
        assert!(site_correction(&routes, &installed, "example.org").is_none());
        assert!(site_correction(&routes, &[], "com.xingin.xhs").is_none());
        installed.push(installed[0].clone());
        assert!(site_correction(&routes, &installed, "com.xingin.xhs").is_none());
        installed.pop();
        routes.apps.insert("com.xingin.xhs".into(), "QA-US".into());
        assert!(site_correction(&routes, &installed, "com.xingin.xhs").is_none());
        let config = nsh_engine::EngineConfig {
            ui_sets: vec![widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<CorrectionPreview>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.set_viewport(nsh_core::Size::new(px(320.), px(720.)))
            .unwrap();
        app.wait_for("com.xingin.xhs → QA-JP").unwrap();
        app.wait_for("pending").unwrap();
        app.press(t().rules.convert_confirm).unwrap();
        app.wait_for("confirmed").unwrap();
    }

    #[test]
    fn android_explicit_rule_types_survive_reload() {
        let mut routes = clashlite::routing::Routes::default();
        for (name, site) in [("com.xingin.xhs", false), ("example.org", true)] {
            let map = if route_is_site(true, true, site, name) {
                &mut routes.sites
            } else {
                &mut routes.apps
            };
            map.insert(name.into(), "DIRECT".into());
        }
        let saved = serde_json::to_vec(&routes).unwrap();
        let restored: clashlite::routing::Routes = serde_json::from_slice(&saved).unwrap();
        assert_eq!(restored.apps["com.xingin.xhs"], "DIRECT");
        assert_eq!(restored.sites["example.org"], "DIRECT");
        assert!(!route_is_site(false, true, false, "com.xingin.xhs"));
        assert!(route_is_site(true, false, false, "example.org"));
    }

    #[test]
    fn assignments_move_local_apps_and_removal_restores_them() {
        let app = |exe: &str| apps::Application {
            exe: exe.into(),
            label: exe.into(),
            search: exe.to_lowercase(),
            shortcut: String::new(),
            parents: vec![],
            running: false,
            shared_uid: None,
        };
        let catalog = [app("Player.exe"), app("player.exe"), app("Mail.exe")];
        assert_eq!(app_name(&catalog[0]), "Player.exe");
        let mut labeled = app("MiService.exe");
        labeled.label = "MiService".into();
        assert_eq!(app_name(&labeled), "MiService.exe");
        let mut routes = clashlite::routing::Routes::default();
        routes.sites.insert("example.org".into(), "DIRECT".into());
        assert_eq!(local_apps(&catalog, &routes, "").len(), 2);
        routes.apps.insert("PLAYER.EXE".into(), "DIRECT".into());
        assert_eq!(local_apps(&catalog, &routes, "").len(), 1);
        assert!(local_apps(&catalog, &routes, "play").is_empty());
        routes.apps.clear();
        assert_eq!(local_apps(&catalog, &routes, "play"), [0]);
    }
    #[test]
    fn filter_keeps_websites_out_of_process_states() {
        for (assigned, state, expected) in [
            (true, None, [true, true, false, false, false]),
            (true, Some(true), [true, true, false, true, false]),
            (false, Some(false), [true, false, true, false, true]),
        ] {
            assert_eq!(
                std::array::from_fn(|i| matches_filter(i, assigned, state)),
                expected
            );
        }
    }
}
