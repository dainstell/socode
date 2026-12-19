//! The board's top: the board and sprint (with the sprint switcher), the
//! summary strip (days left, progress, counts), the toolbar (search,
//! "Only mine", the assignee facepile, filters, swimlanes, backlog), the
//! inline notices, and the sprint list in Sprint mode's rail.
use super::{Event, SprintBoardView, caption, card, menus, model};
use crate::theme::*;
use gpui::{
    AnyElement, Context, Focusable, FontWeight, Hsla, Role, SharedString, Window, div, prelude::*,
    px, relative, rgb,
};
use socode_core::integrations::{sprint::SprintState, views::ViewKind};

fn amber() -> Hsla {
    rgb(0xf59e0b).into()
}

/// "just now", "4 min ago", "3 h ago", "2 d ago".
fn ago(at_ms: u64) -> String {
    let minutes = socode_core::time::now_ms().saturating_sub(at_ms) / 60_000;
    match minutes {
        0 => "just now".into(),
        1..60 => format!("{minutes} min ago"),
        60..1440 => format!("{} h ago", minutes / 60),
        _ => format!("{} d ago", minutes / 1440),
    }
}

/// Every control in the header and toolbar is this tall.
pub(super) const CONTROL: f32 = 28.;

/// A plain button with a label: secondary actions.
pub(super) fn button(name: &'static str, label: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(name)
        .debug_selector(move || name.into())
        .role(Role::Button)
        .aria_label(label)
        .flex_shrink_0()
        .h(px(CONTROL))
        .px_2p5()
        .rounded(px(8.))
        .flex()
        .items_center()
        .gap_1p5()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(content(0.72))
        .bg(content(0.045))
        .cursor_pointer()
        .hover(|s| s.bg(content(0.085)).text_color(content(0.95)))
}

/// A button that stays lit while its setting is on.
fn toggle(name: &'static str, label: &'static str, on: bool) -> gpui::Stateful<gpui::Div> {
    let accent = accent_color();
    button(name, label)
        .aria_selected(on)
        .when(on, |d| d.bg(accent.opacity(0.14)).text_color(accent))
}

/// A hairline between groups of controls.
fn divider() -> gpui::Div {
    div()
        .w(px(1.))
        .h(px(16.))
        .flex_shrink_0()
        .mx_1()
        .bg(content(0.1))
}

pub(super) fn header(view: &mut SprintBoardView, cx: &mut Context<SprintBoardView>) -> AnyElement {
    let Some(data) = view.data.as_ref() else {
        return div().into_any_element();
    };
    let sprint = data.board.sprint.clone();
    let fetched = data.board.fetched_at;
    let name = sprint
        .as_ref()
        .map_or("No sprint".to_owned(), |s| s.name.clone());
    let range = sprint.as_ref().and_then(model::range_label);
    let state = sprint.as_ref().map(|s| s.state);
    let url = view.board_url();
    let switcher = div()
        .id("sprint-switcher")
        .debug_selector(|| "sprint-switcher".into())
        .role(Role::Button)
        .aria_label("Choose a sprint")
        .tooltip(tip("Choose a sprint"))
        .relative()
        .min_w_0()
        .h(px(32.))
        .ml(px(-8.))
        .px_2()
        .rounded(px(8.))
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .hover(|s| s.bg(content(0.06)))
        .child(view.anchors.sprint.probe())
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(content(0.95))
                .child(name),
        )
        .when_some(state, |d, state| {
            d.child(menus::pill(state.label(), menus::state_color(state)))
        })
        .child(icon("chevron-down", 14.).text_color(content(0.5)))
        .on_click(cx.listener(|this, _, _, cx| this.open_menu(menus::Kind::Sprint, cx)));
    let status = if view.loading {
        "Refreshing…".to_owned()
    } else if fetched > 0 {
        format!("Updated {}", ago(fetched))
    } else {
        String::new()
    };
    div()
        .px_5()
        .pt_4()
        .pb_3()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .h(px(16.))
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_size(px(11.5))
                                .text_color(content(0.5))
                                .child(icon("inbox-monday", 12.))
                                .child(div().min_w_0().truncate().child(view.board_name()))
                                .when_some(range, |d, range| {
                                    d.child(div().text_color(content(0.3)).child("/"))
                                        .child(div().flex_shrink_0().child(range))
                                }),
                        )
                        .child(switcher),
                )
                .child(
                    div()
                        .debug_selector(|| "sprint-fetched".into())
                        .flex_shrink_0()
                        .mr_1()
                        .text_size(px(11.))
                        .text_color(content(0.42))
                        .child(status),
                )
                .child(
                    icon_button(
                        "sprint-refresh",
                        super::provider_labels(view.provider).refresh,
                        "refresh-cw",
                    )
                    .debug_selector(|| "sprint-refresh".into())
                    .size(px(CONTROL))
                    .on_click(cx.listener(|this, _, _, cx| this.reload(true, cx))),
                )
                .when_some(url, |d, url| {
                    d.child(
                        icon_button(
                            "sprint-open-board",
                            super::provider_labels(view.provider).open_board,
                            "external-link",
                        )
                        .debug_selector(|| "sprint-open-board".into())
                        .size(px(CONTROL))
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                })
                .when(!view.bound, |d| {
                    d.child(
                        button("sprint-change-board", "Change board")
                            .child("Change board")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.change_board(window, cx)),
                            ),
                    )
                }),
        )
        .child(summary(view))
        .into_any_element()
}

/// A labelled figure in the summary strip: a caption over its value.
fn stat(label: &'static str, value: String, tint: Option<Hsla>) -> gpui::Div {
    div()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(caption(label))
        .child(
            div()
                .h(px(18.))
                .flex()
                .items_center()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tint.unwrap_or(content(0.9)))
                .child(value),
        )
}

fn rule() -> gpui::Div {
    div().w(px(1.)).h(px(28.)).flex_shrink_0().bg(content(0.08))
}

/// One calm line of figures under the title: time, progress, cards,
/// mine and the goal, split by hairlines rather than boxed.
fn summary(view: &SprintBoardView) -> AnyElement {
    let Some(data) = view.data.as_ref() else {
        return div().into_any_element();
    };
    let s = &data.board.summary;
    let by_points = s.points_total > 0.;
    let progress = s.progress.clamp(0., 1.);
    let accent = accent_color();
    let detail = if by_points {
        format!(
            "{} of {} pts",
            model::points_label(s.points_done),
            model::points_label(s.points_total)
        )
    } else {
        format!("{} of {} cards", s.done, s.cards)
    };
    let days = s.days_left.map(|d| {
        let tint = (d <= 2).then(amber);
        stat("Time", model::days_left_label(d), tint)
    });
    let mine = view.me().map(|me| {
        let n = data
            .board
            .cards()
            .filter(|c| c.people_ids.iter().any(|p| p == me))
            .count();
        stat("Mine", n.to_string(), None)
    });
    let goal = (data.board.sprint.as_ref())
        .and_then(|s| s.goal.clone())
        .filter(|g| !g.trim().is_empty());
    let mut parts: Vec<AnyElement> = Vec::new();
    if let Some(days) = days {
        parts.push(days.into_any_element());
    }
    parts.push(
        div()
            .debug_selector(|| "sprint-progress".into())
            .w(px(240.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(caption("Progress"))
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(content(0.55))
                            .child(detail),
                    ),
            )
            .child(
                div()
                    .h(px(18.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .h(px(6.))
                            .rounded_full()
                            .bg(content(0.08))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(progress))
                                    .rounded_full()
                                    .bg(accent),
                            ),
                    )
                    .child(
                        div()
                            .w(px(34.))
                            .text_right()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(content(0.9))
                            .child(format!("{}%", (progress * 100.).round())),
                    ),
            )
            .into_any_element(),
    );
    parts.push(stat("Cards", format!("{} / {}", s.done, s.cards), None).into_any_element());
    if let Some(mine) = mine {
        parts.push(mine.into_any_element());
    }
    if let Some(goal) = goal {
        parts.push(
            div()
                .flex_1()
                .min_w(px(120.))
                .max_w(px(420.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(caption("Goal"))
                .child(
                    div()
                        .h(px(18.))
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(content(0.8))
                        .child(goal),
                )
                .into_any_element(),
        );
    }
    let count = parts.len();
    let mut row = div()
        .debug_selector(|| "sprint-summary".into())
        .min_w_0()
        .flex()
        .items_center()
        .gap_4()
        .overflow_hidden();
    for (ix, part) in parts.into_iter().enumerate() {
        row = row.child(part);
        if ix + 1 < count {
            row = row.child(rule());
        }
    }
    row.when(data.board.truncated, |d| {
        d.child(
            div()
                .debug_selector(|| "sprint-truncated".into())
                .flex_shrink_0()
                .h(px(22.))
                .px_2()
                .rounded_full()
                .bg(amber().opacity(0.12))
                .flex()
                .items_center()
                .gap_1()
                .text_size(px(11.))
                .text_color(amber())
                .child(icon("alert-circle", 12.).text_color(amber()))
                .child(format!("Showing the first {} items", s.cards)),
        )
    })
    .into_any_element()
}

/// The board's monday views as tabs, as monday's own view bar: "All", then
/// each view; the pinned one carries a pin and opens by default. A view
/// with rules the board cannot apply says so at the end.
pub(super) fn view_tabs(
    view: &mut SprintBoardView,
    cx: &mut Context<SprintBoardView>,
) -> Option<AnyElement> {
    if view.views.list.is_empty() {
        return None;
    }
    let pinned = view.pinned_view();
    let current = view.view.clone();
    let partial = current
        .as_ref()
        .is_some_and(|id| view.views.partial.contains(id));
    let tab = |ix: usize,
               id: Option<String>,
               name: String,
               glyph: &'static str,
               pin: bool,
               cx: &mut Context<SprintBoardView>| {
        let on = current == id;
        let selector = format!("sprint-view-{}", id.clone().unwrap_or_else(|| "all".into()));
        let (pick, menu) = (id.clone(), id.clone());
        // The shown view is a lit plate: ink fill, the base surface as text.
        let ink = move |alpha: f32| {
            if on {
                background_base().opacity(alpha)
            } else {
                content(alpha)
            }
        };
        div()
            .id(("sprint-view-tab", ix))
            .debug_selector(move || selector.clone())
            .role(Role::Tab)
            .aria_label(SharedString::from(name.clone()))
            .aria_selected(on)
            .group("sprint-view-tab")
            .flex_shrink_0()
            .max_w(px(220.))
            .h(px(CONTROL))
            .px_2p5()
            .rounded(px(8.))
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(px(12.5))
            .font_weight(if on {
                FontWeight::MEDIUM
            } else {
                FontWeight::NORMAL
            })
            .text_color(ink(if on { 1. } else { 0.62 }))
            .cursor_pointer()
            .when(on, |d| d.bg(content(0.94)))
            .when(!on, |d| {
                d.hover(|s| s.bg(content(0.06)).text_color(content(0.95)))
            })
            .child(icon(glyph, 13.).text_color(ink(if on { 0.9 } else { 0.5 })))
            .child(div().min_w_0().truncate().child(name))
            .when(pin, |d| {
                d.child(
                    div()
                        .debug_selector(|| "sprint-view-pinned".into())
                        .child(icon("pin", 11.).text_color(ink(if on { 0.8 } else { 0.5 }))),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| this.choose_view(pick.clone(), cx)))
            .when_some(menu, |d, id| {
                d.on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                        this.open_menu_at(menus::Kind::View(id.clone()), event.position, cx);
                        cx.stop_propagation();
                    }),
                )
            })
            .into_any_element()
    };
    let mut tabs = vec![tab(0, None, "All".into(), "list-bullet", false, cx)];
    let list = view.views.list.clone();
    for (ix, v) in list.iter().enumerate() {
        let glyph = match v.kind {
            ViewKind::Kanban => "kanban",
            ViewKind::Table => "db-table",
            ViewKind::Other => "chart-square",
        };
        let pin = pinned.as_deref() == Some(v.id.as_str());
        tabs.push(tab(
            ix + 1,
            Some(v.id.clone()),
            v.name.clone(),
            glyph,
            pin,
            cx,
        ));
    }
    Some(
        div()
            .debug_selector(|| "sprint-views".into())
            .px_5()
            .pb_3()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id("sprint-view-strip")
                    .role(Role::TabList)
                    .aria_label("monday views")
                    .flex_1()
                    .min_w_0()
                    .overflow_x_scroll()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(tabs),
            )
            .when(partial, |d| {
                d.child(
                    div()
                        .id("sprint-view-partial")
                        .debug_selector(|| "sprint-view-partial".into())
                        .tooltip(tip(
                            "Some of this view's rules (relative dates, dropdowns, teams) \
                             cannot be applied here, so the board may show more cards than \
                             monday.com does.",
                        ))
                        .flex_shrink_0()
                        .h(px(22.))
                        .px_2()
                        .rounded_full()
                        .bg(amber().opacity(0.12))
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(px(11.))
                        .text_color(amber())
                        .child(icon("alert-circle", 12.).text_color(amber()))
                        .child("Partially applied"),
                )
            })
            .into_any_element(),
    )
}

pub(super) fn toolbar(
    view: &mut SprintBoardView,
    window: &mut Window,
    cx: &mut Context<SprintBoardView>,
) -> AnyElement {
    let focused = view.inputs.search.focus_handle(cx).is_focused(window);
    let mine = view.filters.mine;
    let narrowing = view.filters.narrowing() - usize::from(mine);
    let people = (view.data.as_ref())
        .map(|d| model::people(d.board.cards()))
        .unwrap_or_default();
    let backlog_count = view.backlog.as_ref().map(Vec::len);
    let search = div()
        .id("sprint-search")
        .debug_selector(|| "sprint-search".into())
        .flex_shrink_0()
        .w(px(240.))
        .h(px(CONTROL))
        .px_2p5()
        .rounded(px(8.))
        .border_1()
        .border_color(if focused {
            accent_color().opacity(0.6)
        } else {
            gpui::transparent_black()
        })
        .bg(content(if focused { 0.02 } else { 0.045 }))
        .flex()
        .items_center()
        .gap_2()
        .child(icon("search", 13.).text_color(content(0.45)))
        .child(div().flex_1().min_w_0().child(view.inputs.search.clone()))
        .when(!focused && view.filters.query.is_empty(), |d| {
            d.child(
                div()
                    .px_1()
                    .rounded(px(4.))
                    .bg(content(0.06))
                    .text_size(px(10.5))
                    .text_color(content(0.45))
                    .child("⌘F"),
            )
        });
    let swimlanes = div()
        .id("sprint-swimlanes")
        .role(Role::TabList)
        .aria_label("Swimlanes")
        .flex_shrink_0()
        .h(px(CONTROL))
        .p(px(2.))
        .rounded(px(8.))
        .bg(content(0.045))
        .flex()
        .items_center()
        .gap(px(2.))
        .children(model::Swimlane::ALL.into_iter().map(|s| {
            let on = view.prefs.swimlane == s;
            let name = format!("sprint-swimlane-{}", s.id());
            div()
                .id(SharedString::from(name.clone()))
                .debug_selector(move || name.clone())
                .role(Role::Tab)
                .aria_label(s.label())
                .aria_selected(on)
                .h_full()
                .px_2p5()
                .rounded(px(6.))
                .flex()
                .items_center()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(content(if on { 0.95 } else { 0.55 }))
                .when(on, |d| d.bg(card::fill(false)).shadow(card::lifted(false)))
                .cursor_pointer()
                .hover(|st| st.text_color(content(0.95)))
                .child(if s == model::Swimlane::None {
                    "No lanes"
                } else {
                    s.label()
                })
                .on_click(cx.listener(move |this, _, _, cx| this.set_swimlane(s, cx)))
        }));
    div()
        .px_5()
        .pb_3()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(search)
        .child(
            toggle("sprint-mine", "Only mine", mine)
                .child(icon("account-user", 13.).text_color(if mine {
                    accent_color()
                } else {
                    content(0.5)
                }))
                .child("Only mine")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.filters.mine = !this.filters.mine;
                    cx.notify();
                })),
        )
        .child(facepile_filter(view, &people, cx))
        .child(
            toggle("sprint-filter", "Filter", narrowing > 0)
                .relative()
                .child(view.anchors.filter.probe())
                .child(icon("filter", 13.))
                .child("Filter")
                .when(narrowing > 0, |d| {
                    d.child(
                        div()
                            .h(px(16.))
                            .min_w(px(16.))
                            .px(px(4.))
                            .rounded_full()
                            .bg(accent_color())
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(10.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(white(1.))
                            .child(narrowing.to_string()),
                    )
                })
                .on_click(cx.listener(|this, _, _, cx| this.open_menu(menus::Kind::Filter, cx))),
        )
        .child(divider())
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(11.5))
                .text_color(content(0.45))
                .child("Group"),
        )
        .child(swimlanes)
        .child(div().flex_1())
        .child(
            toggle("sprint-backlog-toggle", "Backlog", view.prefs.backlog)
                .child(icon("archive", 13.))
                .child("Backlog")
                .when_some(backlog_count, |d, n| {
                    d.child(
                        div()
                            .text_size(px(11.))
                            .text_color(content(0.45))
                            .child(n.to_string()),
                    )
                })
                .on_click(cx.listener(|this, _, _, cx| this.toggle_backlog(cx))),
        )
        .into_any_element()
}

/// The board's people as avatars; a click keeps their cards only.
fn facepile_filter(
    view: &SprintBoardView,
    people: &[model::Person],
    cx: &mut Context<SprintBoardView>,
) -> AnyElement {
    const SHOWN: usize = 6;
    let accent = accent_color();
    let ring = inset_pane_fill();
    let more = people.len().saturating_sub(SHOWN);
    div()
        .id("sprint-people")
        .debug_selector(|| "sprint-people".into())
        .relative()
        .flex_shrink_0()
        .h(px(CONTROL))
        .px_1()
        .flex()
        .items_center()
        .child(view.anchors.people.probe())
        .children(people.iter().take(SHOWN).enumerate().map(|(ix, person)| {
            let on = view.filters.people.contains(&person.name);
            let name = person.name.clone();
            let hint = if on {
                format!("{}: show everyone's cards", person.name)
            } else {
                format!("{}: show only their cards", person.name)
            };
            div()
                .id(("sprint-person", ix))
                .debug_selector(move || format!("sprint-person-{ix}"))
                .role(Role::Switch)
                .aria_label(SharedString::from(person.name.clone()))
                .aria_selected(on)
                .tooltip(tip(hint))
                .when(ix > 0, |d| d.ml(px(-6.)))
                .rounded_full()
                .border_2()
                .border_color(if on { accent } else { ring })
                .cursor_pointer()
                .hover(|s| s.mt(px(-2.)))
                .child(menus::avatar(&person.name, 22.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    model::Filters::toggle(&mut this.filters.people, &name);
                    cx.notify();
                }))
        }))
        .when(more > 0, |d| {
            d.child(
                div()
                    .id("sprint-people-more")
                    .debug_selector(|| "sprint-people-more".into())
                    .role(Role::Button)
                    .aria_label("More people")
                    .tooltip(tip("More people"))
                    .ml(px(-6.))
                    .size(px(26.))
                    .rounded_full()
                    .border_2()
                    .border_color(ring)
                    .bg(content(0.08))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(content(0.65))
                    .cursor_pointer()
                    .child(format!("+{more}"))
                    .on_click(
                        cx.listener(|this, _, _, cx| this.open_menu(menus::Kind::People, cx)),
                    ),
            )
        })
        .into_any_element()
}

/// One line above the lanes: why the board is stale or partial.
fn notice(name: &'static str, text: String, warn: bool, action: Option<AnyElement>) -> AnyElement {
    let tint = if warn { amber() } else { content(0.6) };
    div()
        .debug_selector(move || name.into())
        .mx_5()
        .mb_3()
        .min_h(px(40.))
        .pl_3()
        .pr_1p5()
        .py_1p5()
        .rounded(px(10.))
        .bg(if warn {
            tint.opacity(0.1)
        } else {
            content(0.045)
        })
        .flex()
        .items_center()
        .gap_2()
        .text_size(px(12.))
        .text_color(content(0.8))
        .child(icon("alert-circle", 13.).text_color(tint))
        .child(div().flex_1().min_w_0().child(text))
        .children(action)
        .into_any_element()
}

pub(super) fn notices(
    view: &mut SprintBoardView,
    cx: &mut Context<SprintBoardView>,
) -> Vec<AnyElement> {
    let mut out = Vec::new();
    let fetched = view.data.as_ref().map_or(0, |d| d.board.fetched_at);
    if view.connected == Some(false) {
        out.push(notice(
            "sprint-offline",
            format!(
                "Showing the copy saved {}. Connect {} to refresh and edit cards.",
                ago(fetched),
                view.provider.label()
            ),
            false,
            Some(
                button("sprint-connect", "Open Settings → Integrations")
                    .child("Open Settings → Integrations")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::OpenIntegrations)))
                    .into_any_element(),
            ),
        ));
    } else if let Some(error) = view.error.clone() {
        out.push(notice(
            "sprint-error",
            format!("{error} Showing the last saved copy."),
            true,
            Some(
                button("sprint-retry", "Retry")
                    .child(icon("refresh-cw", 12.))
                    .child("Retry")
                    .on_click(cx.listener(|this, _, _, cx| this.reload(true, cx)))
                    .into_any_element(),
            ),
        ));
    }
    if view.filters.mine && view.account.is_none() {
        out.push(notice(
            "sprint-no-account",
            format!(
                "Your {} account is not known yet; refresh once connected to see your cards.",
                view.provider.label()
            ),
            false,
            None,
        ));
    }
    out
}

/// The rail's sprint list, newest first.
pub(super) fn rail(view: &mut SprintBoardView, cx: &mut Context<SprintBoardView>) -> AnyElement {
    let current = view.current_sprint_id();
    let sprints = view
        .data
        .as_ref()
        .map(|d| d.sprints.clone())
        .unwrap_or_default();
    let today = super::today();
    div()
        .id("sprint-rail")
        .debug_selector(|| "sprint-rail".into())
        .size_full()
        .overflow_y_scroll()
        .px_2()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(section_label("Sprints"))
        .when(sprints.is_empty(), |d| {
            d.child(
                div()
                    .px_2()
                    .py_1()
                    .text_size(px(12.))
                    .text_color(content(0.4))
                    .child(if view.loading {
                        "Loading…"
                    } else {
                        "No sprints yet"
                    }),
            )
        })
        .children(sprints.into_iter().rev().enumerate().map(|(ix, s)| {
            let on = current.as_deref() == Some(s.id.as_str());
            let id = s.id.clone();
            let sub = match (s.state, s.days_left(today)) {
                (SprintState::Active, Some(days)) => model::days_left_label(days),
                _ => model::range_label(&s).unwrap_or_else(|| s.state.label().into()),
            };
            div()
                .id(("sprint-rail-row", ix))
                .debug_selector(move || format!("sprint-rail-{ix}"))
                .role(Role::Button)
                .aria_label(SharedString::from(s.name.clone()))
                .aria_selected(on)
                .px_2()
                .py(px(6.))
                .rounded(px(8.))
                .flex()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .when(on, |d| d.bg(content(0.08)))
                .hover(|st| st.bg(content(0.06)))
                .child(
                    div()
                        .size(px(8.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(menus::state_color(s.state)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.5))
                                .text_color(content(if on { 0.95 } else { 0.75 }))
                                .child(s.name.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(content(0.42))
                                .child(sub),
                        ),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.choose_sprint(id.clone(), cx)))
        }))
        .into_any_element()
}
