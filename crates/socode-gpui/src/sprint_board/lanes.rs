//! The lanes: one column per status label with its colour, count and
//! points, folding to a strip; optionally split into swimlanes by
//! assignee or priority. Cards drag between lanes (a status change) and
//! in from the backlog; a dashed placeholder shows where one will land.
//! Lane headers drag too: the order (and the hidden lanes) is the user's,
//! saved per board (`SprintPrefs::lanes`), monday's label order until then.
use super::{SprintBoardView, card, menus, model};
use crate::{monday_color::swatch, theme::*};
use gpui::{
    AnyElement, ClickEvent, Context, DragMoveEvent, FontWeight, Pixels, Role, SharedString, Window,
    div, prelude::*, px,
};
use socode_core::integrations::sprint::{Card, Lane};

pub(super) const LANE_WIDTH: f32 = 284.;
const FOLDED_WIDTH: f32 = 44.;
const GAP: f32 = 12.;
/// Lanes and the backlog: one radius, one fill, no outline at rest.
pub(super) const LANE_RADIUS: f32 = 12.;
const HEADER_HEIGHT: f32 = 32.;

/// The quiet surface lanes and the backlog sit on.
pub(super) fn lane_fill() -> gpui::Hsla {
    content(if is_light() { 0.035 } else { 0.03 })
}

/// Where a dragged card would land: a lane, a swimlane row, a place among
/// the cards shown there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub lane: usize,
    pub row: Option<String>,
    pub index: usize,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Drag {
    pub dragging: Option<String>,
    pub from_backlog: bool,
    pub target: Option<Target>,
    /// A board card is over the backlog panel.
    pub backlog_over: bool,
}

impl Drag {
    pub(super) fn active(&self) -> bool {
        self.dragging.is_some() || self.target.is_some() || self.backlog_over
    }
}

/// What follows the pointer while a lane header is dragged.
#[derive(Clone)]
pub(super) struct DraggedLane {
    pub title: String,
    pub color: gpui::Hsla,
}

impl gpui::Render for DraggedLane {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(HEADER_HEIGHT))
            .px_3()
            .rounded(px(8.))
            .border_1()
            .border_color(accent_color().opacity(0.6))
            .bg(floating_fill())
            .shadow(card::lifted(true))
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(content(0.95))
            .child(div().size(px(8.)).rounded_full().bg(self.color))
            .child(self.title.clone())
    }
}

impl SprintBoardView {
    /// The cards lane `lane` shows in swimlane `row` after the filters.
    pub(super) fn cell_cards(&self, lane: &Lane, row: Option<&str>) -> Vec<Card> {
        lane.cards
            .iter()
            .filter(|c| self.keeps(c))
            .filter(|c| row.is_none_or(|row| model::row_key(c, self.prefs.swimlane) == row))
            .cloned()
            .collect()
    }

    fn begin_drag(&mut self, dragged: &card::DraggedCard) {
        if self.drag.dragging.as_deref() != Some(dragged.id.as_str()) {
            self.drag.dragging = Some(dragged.id.clone());
            self.drag.from_backlog = dragged.from_backlog;
            self.hovered = None;
            self.menu = None;
        }
    }

    /// The place at height `y` in a cell: past every card whose middle is above.
    fn retarget(&mut self, lane: usize, row: Option<String>, y: Pixels, cx: &mut Context<Self>) {
        let Some(data) = self.data.as_ref() else {
            return;
        };
        let Some(l) = data.board.lanes.get(lane) else {
            return;
        };
        let dragged = self.drag.dragging.clone();
        let index = self
            .cell_cards(l, row.as_deref())
            .iter()
            .filter(|c| Some(&c.id) != dragged.as_ref())
            .filter_map(|c| self.slots.get(&c.id).and_then(|s| s.get()))
            .filter(|bounds| y > bounds.center().y)
            .count();
        let target = Some(Target { lane, row, index });
        if self.drag.target != target {
            self.drag.target = target;
            self.drag.backlog_over = false;
            cx.notify();
        }
    }

    /// A place among the cards a cell shows, as a place in its whole lane.
    fn lane_index(&self, target: &Target, dragged: &str) -> Option<usize> {
        let lane = self.data.as_ref()?.board.lanes.get(target.lane)?;
        let shown: Vec<Card> = self
            .cell_cards(lane, target.row.as_deref())
            .into_iter()
            .filter(|c| c.id != dragged)
            .collect();
        let rest: Vec<&Card> = lane.cards.iter().filter(|c| c.id != dragged).collect();
        Some(match shown.get(target.index) {
            Some(next) => rest
                .iter()
                .position(|c| c.id == next.id)
                .unwrap_or(rest.len()),
            None => match shown.last() {
                Some(last) => rest
                    .iter()
                    .position(|c| c.id == last.id)
                    .map_or(rest.len(), |p| p + 1),
                None => rest.len(),
            },
        })
    }

    pub(super) fn drop_card(&mut self, dragged: &card::DraggedCard, cx: &mut Context<Self>) {
        let target = self.drag.target.take();
        self.drag = Drag::default();
        let Some(target) = target else {
            cx.notify();
            return;
        };
        let index = self.lane_index(&target, &dragged.id);
        if dragged.from_backlog {
            self.move_from_backlog(&dragged.id, target.lane, index, cx);
        } else {
            self.set_status(&dragged.id, target.lane, index, cx);
        }
        self.selected = Some(dragged.id.clone());
        cx.notify();
    }

    pub(super) fn toggle_lane(&mut self, title: String, cx: &mut Context<Self>) {
        if !self.collapsed.remove(&title) {
            self.collapsed.insert(title);
        }
        cx.notify();
    }

    /// Moves lane `title` to place `to` among the lanes shown and saves it.
    pub(super) fn move_lane(&mut self, title: &str, to: usize, cx: &mut Context<Self>) {
        let Some(data) = self.data.as_ref() else {
            return;
        };
        let mut layout = self.layout();
        layout.move_lane(&data.board.lanes, title, to);
        self.set_layout(layout, cx);
    }

    /// Moves lane `title` one place left (`-1`) or right (`1`).
    pub(super) fn nudge_lane(&mut self, title: &str, by: isize, cx: &mut Context<Self>) {
        let Some(data) = self.data.as_ref() else {
            return;
        };
        let shown = self.shown_lanes();
        let Some(at) = shown
            .iter()
            .position(|ix| data.board.lanes[*ix].title() == title)
        else {
            return;
        };
        let to = at as isize + by;
        if to >= 0 && (to as usize) < shown.len() {
            self.move_lane(title, to as usize, cx);
        }
    }

    pub(super) fn hide_lane(&mut self, title: &str, hidden: bool, cx: &mut Context<Self>) {
        let mut layout = self.layout();
        layout.set_hidden(title, hidden);
        self.collapsed.remove(title);
        self.set_layout(layout, cx);
    }

    /// Back to monday's label order, every lane shown.
    pub(super) fn reset_lanes(&mut self, cx: &mut Context<Self>) {
        self.set_layout(model::LaneLayout::default(), cx);
    }

    /// A lane header over shown place `at`.
    fn lane_over(&mut self, title: &str, at: usize, cx: &mut Context<Self>) {
        let next = Some((title.to_owned(), Some(at)));
        if self.lane_drag != next {
            self.lane_drag = next;
            cx.notify();
        }
    }

    fn drop_lane(&mut self, dragged: &DraggedLane, at: usize, cx: &mut Context<Self>) {
        self.lane_drag = None;
        self.move_lane(&dragged.title, at, cx);
        cx.notify();
    }
}

/// Wires a lane (whole, folded or a swimlane header) as a place lane
/// headers drop on.
fn lane_drop_target<E: InteractiveElement + 'static>(
    el: E,
    at: usize,
    cx: &mut Context<SprintBoardView>,
) -> E {
    el.on_drag_move::<DraggedLane>(cx.listener(
        move |this, event: &DragMoveEvent<DraggedLane>, _, cx| {
            if event.bounds.contains(&event.event.position) {
                let title = event.drag(cx).title.clone();
                this.lane_over(&title, at, cx);
            }
        },
    ))
    .on_drop(cx.listener(move |this, dragged: &DraggedLane, _, cx| this.drop_lane(dragged, at, cx)))
}

/// The board under the toolbar.
pub(super) fn board(view: &mut SprintBoardView, cx: &mut Context<SprintBoardView>) -> AnyElement {
    let Some(data) = view.data.as_ref() else {
        return div().flex_1().into_any_element();
    };
    let lanes = data.board.lanes.clone();
    let order = view.shown_lanes();
    let hidden = lanes.len() - order.len();
    let swimlane = view.prefs.swimlane;
    let content_width = order
        .iter()
        .map(|ix| {
            if view.collapsed.contains(lanes[*ix].title()) {
                FOLDED_WIDTH
            } else {
                LANE_WIDTH
            }
        })
        .sum::<f32>()
        + GAP * order.len().saturating_sub(1) as f32
        + if hidden > 0 { GAP + FOLDED_WIDTH } else { 0. };
    let inner = if swimlane == model::Swimlane::None {
        div()
            .h_full()
            .min_w(px(content_width))
            .flex()
            .gap(px(GAP))
            .children(
                order
                    .iter()
                    .enumerate()
                    .map(|(at, ix)| full_lane(view, *ix, at, &lanes[*ix], cx)),
            )
            .when(hidden > 0, |d| d.child(hidden_strip(hidden, cx)))
    } else {
        swimlanes(view, &lanes, &order, hidden, content_width, cx)
    };
    div()
        .id("sprint-lanes")
        .debug_selector(|| "sprint-lanes".into())
        .flex_1()
        .min_w_0()
        .min_h_0()
        .px_5()
        .pb_5()
        .pt_1()
        .when(swimlane == model::Swimlane::None, |d| d.overflow_x_scroll())
        .when(swimlane != model::Swimlane::None, |d| d.overflow_scroll())
        .child(inner)
        .into_any_element()
}

fn lane_points(cards: &[Card]) -> Option<f64> {
    let total: f64 = cards.iter().filter_map(|c| c.points).sum();
    (total > 0.).then_some(total)
}

/// A small square icon control for places with one per lane (ids with an
/// index), with its tooltip.
fn lane_control(
    id: (&'static str, usize),
    selector: String,
    label: String,
    glyph: &'static str,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(SharedString::from(label.clone()))
        .tooltip(tip(label))
        .group("lane-control")
        .size(px(24.))
        .flex_shrink_0()
        .rounded(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_color(content(0.45))
        .hover(|s| s.bg(content(0.08)).text_color(content(0.95)))
        .child(
            icon(glyph, 13.)
                .text_color(content(0.45))
                .group_hover("lane-control", |s| s.text_color(content(0.95))),
        )
}

/// The title field of a card being added to `lane`, under its header.
fn add_card_field(
    view: &SprintBoardView,
    lane: &Lane,
    cx: &mut Context<SprintBoardView>,
) -> Option<AnyElement> {
    if view.adding.as_deref() != Some(lane.title()) {
        return None;
    }
    let creating = view.creating;
    Some(
        div()
            .debug_selector(|| "sprint-new-card".into())
            .mx_1()
            .px_2()
            .py(px(8.))
            .rounded(px(card::RADIUS))
            .border_1()
            .border_color(accent_color().opacity(0.5))
            .bg(content(0.04))
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().child(view.inputs.new_card.clone()))
            .child(if creating {
                div()
                    .text_size(px(11.))
                    .text_color(content(0.45))
                    .child("Adding…")
                    .into_any_element()
            } else {
                lane_control(
                    ("sprint-new-card-cancel", 0),
                    "sprint-new-card-cancel".into(),
                    "Cancel the new card".into(),
                    "x",
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.adding = None;
                    cx.notify();
                }))
                .into_any_element()
            })
            .into_any_element(),
    )
}

/// A lane's header: its colour, title, count and points, the fold and the
/// lane menu. It drags to reorder the lanes.
fn lane_header(
    ix: usize,
    lane: &Lane,
    shown: usize,
    cx: &mut Context<SprintBoardView>,
) -> AnyElement {
    let color = swatch(lane.color.as_deref());
    let title = lane.title().to_owned();
    let (fold, menu) = (title.clone(), title.clone());
    let dragged = DraggedLane {
        title: title.clone(),
        color,
    };
    div()
        .id(("sprint-lane-header", ix))
        .debug_selector(move || format!("sprint-lane-header-{ix}"))
        .h(px(HEADER_HEIGHT))
        .flex_shrink_0()
        .pl_2()
        .pr_1()
        .rounded(px(8.))
        .flex()
        .items_center()
        .gap_2()
        .cursor(gpui::CursorStyle::OpenHand)
        .hover(|s| s.bg(content(0.04)))
        .on_drag(dragged, |lane, _, _, cx| cx.new(|_| lane.clone()))
        .child(div().size(px(8.)).flex_shrink_0().rounded_full().bg(color))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(content(0.9))
                .child(title.clone()),
        )
        .child(
            div()
                .flex_shrink_0()
                .h(px(18.))
                .min_w(px(20.))
                .px(px(6.))
                .rounded_full()
                .bg(content(0.07))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(content(0.6))
                .child(shown.to_string()),
        )
        .when_some(lane_points(&lane.cards), |d, points| {
            d.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(content(0.42))
                    .child(format!("{} pts", model::points_label(points))),
            )
        })
        .child(div().flex_1())
        .child({
            let lane = title.clone();
            lane_control(
                ("sprint-lane-add", ix),
                format!("sprint-lane-add-{ix}"),
                format!("Add a card to {title}"),
                "plus",
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.start_adding(lane.clone(), window, cx);
                cx.stop_propagation();
            }))
        })
        .child(
            lane_control(
                ("sprint-lane-fold", ix),
                format!("sprint-lane-fold-{ix}"),
                format!("Fold {title}"),
                "fold-vertical",
            )
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_lane(fold.clone(), cx))),
        )
        .child(
            lane_control(
                ("sprint-lane-menu", ix),
                format!("sprint-lane-menu-{ix}"),
                format!("{title} lane options"),
                "more-horizontal",
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                this.open_menu_at(menus::Kind::Lane(menu.clone()), event.position(), cx);
                cx.stop_propagation();
            })),
        )
        .into_any_element()
}

/// A folded lane: a slim strip with its colour, count and title.
fn folded_lane(
    ix: usize,
    at: usize,
    lane: &Lane,
    shown: usize,
    over: bool,
    cx: &mut Context<SprintBoardView>,
) -> AnyElement {
    let color = swatch(lane.color.as_deref());
    let title = lane.title().to_owned();
    let label = format!("Unfold {title}");
    let strip = div()
        .id(("sprint-lane-folded", ix))
        .debug_selector(move || format!("sprint-lane-folded-{ix}"))
        .role(Role::Button)
        .aria_label(SharedString::from(label.clone()))
        .tooltip(tip(label))
        .w(px(FOLDED_WIDTH))
        .flex_shrink_0()
        .h_full()
        .py_3()
        .rounded(px(LANE_RADIUS))
        .bg(lane_fill())
        .when(over, |d| {
            d.border_1().border_color(accent_color().opacity(0.6))
        })
        .flex()
        .flex_col()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .hover(|s| s.bg(content(0.06)))
        .child(div().size(px(8.)).rounded_full().bg(color))
        .child(
            div()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(content(0.6))
                .child(shown.to_string()),
        )
        .child(icon("unfold-vertical", 12.).text_color(content(0.45)))
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_lane(title.clone(), cx)));
    lane_drop_target(strip, at, cx).into_any_element()
}

/// The strip after the lanes when some are hidden; it lists them.
fn hidden_strip(hidden: usize, cx: &mut Context<SprintBoardView>) -> AnyElement {
    let label = if hidden == 1 {
        "1 hidden lane".to_owned()
    } else {
        format!("{hidden} hidden lanes")
    };
    div()
        .id("sprint-hidden-lanes")
        .debug_selector(|| "sprint-hidden-lanes".into())
        .role(Role::Button)
        .aria_label(SharedString::from(label.clone()))
        .tooltip(tip(format!("{label}: show them again")))
        .w(px(FOLDED_WIDTH))
        .flex_shrink_0()
        .h_full()
        .py_3()
        .rounded(px(LANE_RADIUS))
        .border_1()
        .border_dashed()
        .border_color(content(0.1))
        .flex()
        .flex_col()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .hover(|s| s.bg(content(0.04)))
        .child(icon("eye", 13.).text_color(content(0.5)))
        .child(
            div()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(content(0.55))
                .child(hidden.to_string()),
        )
        .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
            this.open_menu_at(menus::Kind::HiddenLanes, event.position(), cx)
        }))
        .into_any_element()
}

/// The dashed shape a dragged card leaves where it would land.
fn placeholder(height: Pixels) -> AnyElement {
    div()
        .debug_selector(|| "sprint-placeholder".into())
        .flex_shrink_0()
        .h(height)
        .rounded(px(card::RADIUS))
        .border_1()
        .border_dashed()
        .border_color(accent_color().opacity(0.55))
        .bg(accent_color().opacity(0.05))
        .into_any_element()
}

/// The cards of one cell, the placeholder among them, and the drop wiring.
fn cell(
    view: &mut SprintBoardView,
    lane_ix: usize,
    lane: &Lane,
    row: Option<String>,
    cx: &mut Context<SprintBoardView>,
) -> gpui::Div {
    let dragging = view.drag.dragging.clone();
    let here = view
        .drag
        .target
        .as_ref()
        .is_some_and(|t| t.lane == lane_ix && t.row == row);
    let targeted = view.drag.target.is_some();
    let cards: Vec<Card> = view
        .cell_cards(lane, row.as_deref())
        .into_iter()
        .filter(|c| !(targeted && dragging.as_ref() == Some(&c.id)))
        .collect();
    let empty = cards.is_empty();
    let mut items: Vec<AnyElement> = cards
        .iter()
        .map(|c| {
            let dim = !targeted && dragging.as_ref() == Some(&c.id);
            let el = card::card(view, c, false, cx);
            if dim {
                div().opacity(0.4).child(el).into_any_element()
            } else {
                el
            }
        })
        .collect();
    if here && let Some(target) = &view.drag.target {
        let height = (dragging.as_ref())
            .and_then(|id| view.slots.get(id))
            .and_then(|s| s.get())
            .map_or(px(72.), |b| b.size.height);
        items.insert(target.index.min(items.len()), placeholder(height));
    }
    let move_row = row.clone();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .on_drag_move::<card::DraggedCard>(cx.listener(
            move |this, event: &DragMoveEvent<card::DraggedCard>, _, cx| {
                if event.bounds.contains(&event.event.position) {
                    this.begin_drag(event.drag(cx));
                    this.retarget(lane_ix, move_row.clone(), event.event.position.y, cx);
                }
            },
        ))
        .on_drop(
            cx.listener(|this, dragged: &card::DraggedCard, _, cx| this.drop_card(dragged, cx)),
        )
        .children(items)
        .when(empty && !here, |d| {
            d.child(
                div()
                    .h(px(64.))
                    .rounded(px(card::RADIUS))
                    .border_1()
                    .border_dashed()
                    .border_color(content(if dragging.is_some() { 0.16 } else { 0.07 }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.))
                    .text_color(content(0.35))
                    .child(if dragging.is_some() {
                        "Drop here"
                    } else {
                        "No cards"
                    }),
            )
        })
}

/// A lane drawn whole (no swimlanes): header, then its own scrolling cards.
fn full_lane(
    view: &mut SprintBoardView,
    ix: usize,
    at: usize,
    lane: &Lane,
    cx: &mut Context<SprintBoardView>,
) -> AnyElement {
    let shown = view.cell_cards(lane, None).len();
    let lane_target = (view.lane_drag.as_ref())
        .is_some_and(|(title, to)| *to == Some(at) && title != lane.title());
    if view.collapsed.contains(lane.title()) {
        return folded_lane(ix, at, lane, shown, lane_target, cx);
    }
    let color = swatch(lane.color.as_deref());
    let over = view.drag.target.as_ref().is_some_and(|t| t.lane == ix);
    let lifted = (view.lane_drag.as_ref()).is_some_and(|(title, _)| title == lane.title());
    let cards = cell(view, ix, lane, None, cx);
    let title = lane.title().to_owned();
    let el = div()
        .id(("sprint-lane", ix))
        .debug_selector(move || format!("sprint-lane-{ix}"))
        .role(Role::List)
        .aria_label(SharedString::from(title))
        .w(px(LANE_WIDTH))
        .flex_shrink_0()
        .h_full()
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .rounded(px(LANE_RADIUS))
        .border_1()
        .border_color(if lane_target {
            accent_color().opacity(0.6)
        } else if over {
            color.opacity(0.45)
        } else {
            gpui::transparent_black()
        })
        .bg(if over {
            color.opacity(0.07)
        } else {
            lane_fill()
        })
        .when(lifted, |d| d.opacity(0.5))
        .child(lane_header(ix, lane, shown, cx))
        .children(add_card_field(view, lane, cx))
        .child(
            div()
                .id(("sprint-lane-cards", ix))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .pt_1()
                .pb_2()
                .child(cards.min_h_full()),
        );
    lane_drop_target(el, at, cx).into_any_element()
}

/// The board split into rows: lane headers once, then a band per row.
fn swimlanes(
    view: &mut SprintBoardView,
    lanes: &[Lane],
    order: &[usize],
    hidden: usize,
    width: f32,
    cx: &mut Context<SprintBoardView>,
) -> gpui::Div {
    let swimlane = view.prefs.swimlane;
    let shown: Vec<Card> = order
        .iter()
        .flat_map(|ix| &lanes[*ix].cards)
        .filter(|c| view.keeps(c))
        .cloned()
        .collect();
    let rows = model::rows(shown.iter(), swimlane);
    let mut headers: Vec<AnyElement> = Vec::new();
    for (at, ix) in order.iter().copied().enumerate() {
        let lane = &lanes[ix];
        let count = view.cell_cards(lane, None).len();
        let target = (view.lane_drag.as_ref())
            .is_some_and(|(title, to)| *to == Some(at) && title != lane.title());
        if view.collapsed.contains(lane.title()) {
            headers.push(
                div()
                    .w(px(FOLDED_WIDTH))
                    .flex_shrink_0()
                    .child(folded_lane(ix, at, lane, count, target, cx))
                    .into_any_element(),
            );
            continue;
        }
        let el = div()
            .id(("sprint-swimlane-header", ix))
            .w(px(LANE_WIDTH))
            .flex_shrink_0()
            .p_1()
            .rounded(px(LANE_RADIUS))
            .bg(lane_fill())
            .border_1()
            .border_color(if target {
                accent_color().opacity(0.6)
            } else {
                gpui::transparent_black()
            })
            .child(lane_header(ix, lane, count, cx))
            .children(add_card_field(view, lane, cx));
        headers.push(lane_drop_target(el, at, cx).into_any_element());
    }
    if hidden > 0 {
        headers.push(
            div()
                .h(px(HEADER_HEIGHT + 10.))
                .child(hidden_strip(hidden, cx))
                .into_any_element(),
        );
    }
    let mut column = div()
        .min_w(px(width))
        .flex()
        .flex_col()
        .gap_4()
        .child(div().flex().gap(px(GAP)).children(headers));
    for (rix, row) in rows.into_iter().enumerate() {
        let count = shown
            .iter()
            .filter(|c| model::row_key(c, swimlane) == row.key)
            .count();
        let label: AnyElement = match swimlane {
            model::Swimlane::Assignee if row.key != model::UNASSIGNED => {
                menus::avatar(&row.key, 20.).into_any_element()
            }
            model::Swimlane::Priority if row.key != model::NO_PRIORITY => div()
                .size(px(8.))
                .rounded_full()
                .bg(swatch(row.color.as_deref()))
                .into_any_element(),
            _ => icon("circle-dashed", 14.)
                .text_color(content(0.45))
                .into_any_element(),
        };
        let cells: Vec<AnyElement> = order
            .iter()
            .copied()
            .map(|ix| {
                let lane = &lanes[ix];
                if view.collapsed.contains(lane.title()) {
                    return div().w(px(FOLDED_WIDTH)).flex_shrink_0().into_any_element();
                }
                let over =
                    view.drag.target.as_ref().is_some_and(|t| {
                        t.lane == ix && t.row.as_deref() == Some(row.key.as_str())
                    });
                div()
                    .w(px(LANE_WIDTH))
                    .flex_shrink_0()
                    .p_2()
                    .rounded(px(LANE_RADIUS))
                    .bg(if over {
                        swatch(lane.color.as_deref()).opacity(0.07)
                    } else {
                        content(0.02)
                    })
                    .child(cell(view, ix, lane, Some(row.key.clone()), cx))
                    .into_any_element()
            })
            .collect();
        column = column.child(
            div()
                .id(("sprint-swimlane", rix))
                .debug_selector(move || format!("sprint-swimlane-{rix}"))
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .h(px(28.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_1()
                        .child(label)
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(content(0.9))
                                .child(row.key.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(content(0.45))
                                .child(count.to_string()),
                        )
                        .child(div().flex_1().h(px(1.)).ml_2().bg(content(0.06))),
                )
                .child(div().flex().items_start().gap(px(GAP)).children(cells)),
        );
    }
    column
}
