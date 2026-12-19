//! What the board shows without a sprint to draw: monday.com not
//! connected, no board bound to the project (a picker of the account's
//! boards, remembered per project), no sprints found, a failed first
//! load, and loading.
use super::{Event, SprintBoardView, header::button, menus};
use crate::theme::*;
use gpui::{AnyElement, Context, FontWeight, Role, SharedString, div, prelude::*, px};
use socode_core::integrations::monday::sprint as monday_sprint;

/// The first rows the picker lists; the search finds the rest.
const PICKER_ROWS: usize = 200;

/// A centred message with an icon tile and actions.
fn panel(
    name: &'static str,
    glyph: &'static str,
    title: String,
    body: String,
    actions: Vec<AnyElement>,
) -> AnyElement {
    let accent = accent_color();
    div()
        .debug_selector(move || name.into())
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p_6()
        .child(
            div()
                .max_w(px(460.))
                .flex()
                .flex_col()
                .items_center()
                .gap_3()
                .text_center()
                .child(
                    div()
                        .size(px(56.))
                        .rounded(px(16.))
                        .bg(accent.opacity(0.1))
                        .border_1()
                        .border_color(accent.opacity(0.18))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(glyph, 24.).text_color(accent)),
                )
                .child(
                    div()
                        .mt_1()
                        .text_size(px(17.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(content(0.95))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .line_height(px(19.))
                        .text_color(content(0.55))
                        .child(body),
                )
                .when(!actions.is_empty(), |d| {
                    d.child(div().mt_2().flex().gap_2().children(actions))
                }),
        )
        .into_any_element()
}

fn primary(name: &'static str, label: &'static str) -> gpui::Stateful<gpui::Div> {
    let (fill, ink) = primary_action(true).unwrap_or_else(|| {
        let mut ink = shell_fill();
        ink.a = 1.;
        (content(0.92), ink)
    });
    div()
        .id(name)
        .debug_selector(move || name.into())
        .role(Role::Button)
        .aria_label(label)
        .h(px(32.))
        .px_4()
        .rounded(px(9.))
        .bg(fill)
        .text_color(ink)
        .flex()
        .items_center()
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .hover(move |s| s.bg(fill.opacity(0.88)))
        .child(label)
}

fn connect(cx: &mut Context<SprintBoardView>) -> AnyElement {
    primary(
        "sprint-connect-integrations",
        "Open Settings → Integrations",
    )
    .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::OpenIntegrations)))
    .into_any_element()
}

fn retry(cx: &mut Context<SprintBoardView>) -> AnyElement {
    button("sprint-empty-retry", "Retry")
        .child(icon("refresh-cw", 12.))
        .child("Retry")
        .on_click(cx.listener(|this, _, _, cx| this.reload(true, cx)))
        .into_any_element()
}

/// The page instead of the board, or `None` when there is a board.
pub(super) fn state(
    view: &mut SprintBoardView,
    cx: &mut Context<SprintBoardView>,
) -> Option<AnyElement> {
    if view.data.is_some() {
        return None;
    }
    if view.data_dir.is_none() {
        return Some(panel(
            "sprint-unavailable",
            "kanban",
            "Sprints are unavailable".into(),
            "SOCode has no data folder to keep tracker boards in.".into(),
            Vec::new(),
        ));
    }
    let provider = view.provider;
    let not_connected = || {
        (
            format!("{} is not connected", provider.label()),
            format!(
                "Add your {} API token in Settings → Integrations to see your team's sprint, \
                 move cards and start work on them.",
                provider.label()
            ),
        )
    };
    if !view.resolved {
        return Some(loading());
    }
    if view.binding.is_none() {
        if view.connected == Some(false) && view.boards.is_none() {
            let (title, body) = not_connected();
            return Some(panel(
                "sprint-not-connected",
                super::provider_icon(provider),
                title,
                body,
                vec![connect(cx)],
            ));
        }
        return Some(picker(view, cx));
    }
    if view.connected == Some(false) {
        let (title, body) = not_connected();
        return Some(panel(
            "sprint-not-connected",
            super::provider_icon(provider),
            title,
            body,
            vec![connect(cx)],
        ));
    }
    if view.no_sprints {
        let mut actions = vec![retry(cx)];
        if !view.bound {
            actions.push(
                button("sprint-empty-change-board", "Choose another board")
                    .child("Choose another board")
                    .on_click(cx.listener(|this, _, window, cx| this.change_board(window, cx)))
                    .into_any_element(),
            );
        }
        return Some(panel(
            "sprint-no-sprints",
            "kanban",
            "No sprints found".into(),
            format!(
                "SOCode looks for a monday dev Sprints board linked to {}, or boards named \
                 like \"Sprint 14 (16/11 - 30/11)\". Set the sprint source in \
                 {} when your team keeps them differently.",
                view.board_name(),
                socode_core::integrations::ProjectIntegrations::shown_path(view.project.as_deref()),
            ),
            actions,
        ));
    }
    if let Some(error) = view.error.clone()
        && !view.loading
    {
        return Some(panel(
            "sprint-load-error",
            "alert-circle",
            "Could not load the sprint".into(),
            error,
            vec![retry(cx)],
        ));
    }
    Some(loading())
}

fn loading() -> AnyElement {
    let bar = |w: f32, h: f32| div().h(px(h)).w(px(w)).rounded_full().bg(content(0.06));
    let lane = |ix: usize| {
        div()
            .w(px(super::lanes::LANE_WIDTH))
            .flex_shrink_0()
            .h_full()
            .p_2()
            .rounded(px(super::lanes::LANE_RADIUS))
            .bg(super::lanes::lane_fill())
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .h(px(32.))
                    .px_2()
                    .flex()
                    .items_center()
                    .child(bar(96., 10.)),
            )
            .children((0..(3 - ix % 2)).map(|_| {
                div()
                    .h(px(84.))
                    .rounded(px(super::card::RADIUS))
                    .bg(content(0.045))
            }))
    };
    div()
        .debug_selector(|| "sprint-loading".into())
        .size_full()
        .flex()
        .flex_col()
        .gap_4()
        .px_5()
        .pt_4()
        .pb_5()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(bar(140., 10.))
                .child(bar(220., 16.)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_4()
                .child(bar(72., 26.))
                .child(bar(240., 26.))
                .child(bar(72., 26.)),
        )
        .child(
            div()
                .flex()
                .gap_2()
                .child(bar(240., 28.))
                .child(bar(96., 28.))
                .child(bar(80., 28.)),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .gap_3()
                .children((0..4).map(lane)),
        )
        .into_any_element()
}

fn picker(view: &mut SprintBoardView, cx: &mut Context<SprintBoardView>) -> AnyElement {
    let query = view
        .inputs
        .board_query
        .read(cx)
        .content
        .trim()
        .to_lowercase();
    let today = super::today();
    let mut boards: Vec<_> = (view.boards.iter().flatten())
        .filter(|b| {
            query.is_empty()
                || b.name.to_lowercase().contains(&query)
                || b.workspace
                    .as_deref()
                    .is_some_and(|w| w.to_lowercase().contains(&query))
        })
        .cloned()
        .collect();
    // Boards that look like a team's planning boards first.
    boards.sort_by_key(|b| {
        let sprintish = monday_sprint::parse_sprint_name(&b.name, today).is_some()
            || monday_sprint::looks_like_backlog(&b.name)
            || b.name.to_lowercase().contains("task");
        !sprintish
    });
    let status = if view.boards.is_none() && view.loading {
        Some("Loading boards…".to_owned())
    } else if let Some(error) = view.boards_error.clone() {
        Some(error)
    } else if boards.is_empty() && view.boards.is_some() {
        Some(if query.is_empty() {
            format!("No boards in this {} account", view.provider.label())
        } else {
            "No matching boards".to_owned()
        })
    } else {
        None
    };
    let project = (view.project.as_ref())
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "this project".into());
    div()
        .debug_selector(|| "sprint-board-picker".into())
        .size_full()
        .flex()
        .justify_center()
        .pt(px(56.))
        .px_6()
        .child(
            div()
                .w_full()
                .max_w(px(560.))
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .size(px(44.))
                                .rounded(px(13.))
                                .bg(accent_color().opacity(0.1))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon("kanban", 20.).text_color(accent_color())),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .text_size(px(17.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(format!("Choose a board for {project}")),
                                )
                                .child(div().text_size(px(12.)).text_color(content(0.5)).child(
                                    format!(
                                        "Pick the board your team plans sprints on. SOCode \
                                         remembers it for this project; a team can share it in {}.",
                                        socode_core::integrations::ProjectIntegrations::shown_path(
                                            view.project.as_deref()
                                        )
                                    ),
                                )),
                        ),
                )
                .child(
                    div()
                        .mt_2()
                        .h(px(32.))
                        .pl_3()
                        .pr_1()
                        .rounded(px(8.))
                        .bg(content(0.045))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon("search", 13.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(view.inputs.board_query.clone()),
                        )
                        .child(
                            icon_button("sprint-boards-refresh", "Refresh boards", "refresh-cw")
                                .on_click(cx.listener(|this, _, _, cx| this.reload(true, cx))),
                        ),
                )
                .when_some(status, |d, status| {
                    d.child(
                        div()
                            .px_1()
                            .py_2()
                            .text_size(px(12.))
                            .text_color(content(0.5))
                            .child(status),
                    )
                })
                .child(
                    div()
                        .id("sprint-board-results")
                        .max_h(px(440.))
                        .overflow_y_scroll()
                        .p_1()
                        .rounded(px(12.))
                        .bg(content(0.025))
                        .flex()
                        .flex_col()
                        .children(boards.into_iter().take(PICKER_ROWS).map(|board| {
                            let (id, name) = (board.id.clone(), board.name.clone());
                            let selector = format!("sprint-pick-{id}");
                            let sprintish =
                                monday_sprint::parse_sprint_name(&board.name, today).is_some();
                            div()
                                .id(SharedString::from(selector.clone()))
                                .debug_selector(move || selector.clone())
                                .role(Role::Button)
                                .aria_label(SharedString::from(board.name.clone()))
                                .h(px(36.))
                                .px_3()
                                .rounded(px(8.))
                                .flex()
                                .items_center()
                                .gap_2p5()
                                .cursor_pointer()
                                .hover(|s| s.bg(content(0.06)))
                                .child(icon("kanban", 14.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.))
                                        .child(board.name.clone()),
                                )
                                .when(sprintish, |d| {
                                    d.child(menus::pill("Sprint", accent_color()))
                                })
                                .when_some(board.workspace.clone(), |d, w| {
                                    d.child(
                                        div()
                                            .flex_shrink_0()
                                            .max_w(px(160.))
                                            .truncate()
                                            .text_size(px(11.))
                                            .text_color(content(0.42))
                                            .child(w),
                                    )
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.pick_board(id.clone(), name.clone(), cx)
                                }))
                        })),
                ),
        )
        .into_any_element()
}
