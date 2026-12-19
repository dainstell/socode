//! The board's menus: the sprint switcher, filters, the people past the
//! facepile, a card's context menu, lane and view menus. Each is a list of
//! entries in a popover ([`list`], which the card detail's status, priority
//! and assignee menus use too); a pick goes to [`SprintBoardView::pick`].
use super::{SprintBoardView, model};
use crate::{
    monday_color::swatch,
    popover::{Anchor, AnchorSlot, popover},
    theme::*,
};
use gpui::{
    AnyElement, App, ClipboardItem, Context, FontWeight, Hsla, Pixels, Point, Role, SharedString,
    Window, div, hsla, prelude::*, px,
};
use socode_core::integrations::sprint::SprintState;
use std::rc::Rc;

/// What a menu does with a picked entry's id.
pub(super) type OnPick = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// The triggers menus open against.
#[derive(Clone, Default)]
pub(super) struct Anchors {
    pub sprint: AnchorSlot,
    pub filter: AnchorSlot,
    pub people: AnchorSlot,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Sprint,
    Filter,
    People,
    /// A card's context menu.
    Card(String),
    /// A lane header's menu, by lane title.
    Lane(String),
    /// The hidden lanes, to show again.
    HiddenLanes,
    /// A monday view tab's menu, by view id.
    View(String),
}

pub(super) struct Open {
    pub kind: Kind,
    pub at: Option<Point<Pixels>>,
}

pub(super) enum Entry {
    Header(String),
    Separator,
    Item(Item),
}

#[derive(Default)]
pub(super) struct Item {
    pub id: String,
    pub label: String,
    pub detail: Option<String>,
    pub dot: Option<Hsla>,
    pub glyph: Option<&'static str>,
    pub avatar: Option<String>,
    pub badge: Option<(String, Hsla)>,
    pub checked: bool,
}

impl Item {
    pub(super) fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            ..Default::default()
        }
    }
}

/// The color a sprint's state badge wears.
pub(super) fn state_color(state: SprintState) -> Hsla {
    match state {
        SprintState::Active => accent_color(),
        SprintState::Planned => hsla(215. / 360., 0.7, 0.58, 1.),
        SprintState::Completed => content(0.45),
    }
}

impl SprintBoardView {
    pub(super) fn open_menu(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let same = self.menu.as_ref().is_some_and(|m| m.kind == kind);
        self.menu = (!same).then_some(Open { kind, at: None });
        cx.notify();
    }

    pub(super) fn open_menu_at(&mut self, kind: Kind, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.menu = Some(Open { kind, at: Some(at) });
        cx.notify();
    }

    fn anchor(&self, open: &Open) -> Anchor {
        if let Some(at) = open.at {
            return Anchor::Point(at);
        }
        let slot = match &open.kind {
            Kind::Sprint => &self.anchors.sprint,
            Kind::Filter => &self.anchors.filter,
            Kind::People => &self.anchors.people,
            // Opened at the pointer.
            Kind::Card(_) | Kind::Lane(_) | Kind::HiddenLanes | Kind::View(_) => {
                &self.anchors.sprint
            }
        };
        Anchor::Slot(slot.clone())
    }

    fn entries(&self, kind: &Kind) -> Vec<Entry> {
        match kind {
            Kind::Sprint => self.sprint_entries(),
            Kind::Filter => self.filter_entries(),
            Kind::People => self.people_entries(),
            Kind::Card(id) => self.card_entries(id),
            Kind::Lane(title) => self.lane_entries(title),
            Kind::HiddenLanes => self.hidden_lane_entries(),
            Kind::View(id) => self.view_entries(id),
        }
    }

    fn lane_entries(&self, title: &str) -> Vec<Entry> {
        let Some(data) = self.data.as_ref() else {
            return Vec::new();
        };
        let shown = self.shown_lanes();
        let at = shown
            .iter()
            .position(|ix| data.board.lanes[*ix].title() == title);
        let folded = self.collapsed.contains(title);
        let mut entries = vec![Entry::Header(title.to_owned())];
        if at.is_some_and(|at| at > 0) {
            entries.push(Entry::Item(Item {
                glyph: Some("arrow-left-2"),
                ..Item::new("left", "Move left")
            }));
        }
        if at.is_some_and(|at| at + 1 < shown.len()) {
            entries.push(Entry::Item(Item {
                glyph: Some("arrow-right-2"),
                ..Item::new("right", "Move right")
            }));
        }
        entries.push(Entry::Item(Item {
            glyph: Some(if folded {
                "unfold-vertical"
            } else {
                "fold-vertical"
            }),
            ..Item::new("fold", if folded { "Unfold" } else { "Fold" })
        }));
        entries.push(Entry::Item(Item {
            glyph: Some("minus"),
            ..Item::new("hide", "Hide lane")
        }));
        entries.extend(self.hidden_lane_entries());
        if !self.layout().is_empty() {
            entries.push(Entry::Separator);
            entries.push(Entry::Item(Item {
                glyph: Some("rotate-ccw"),
                ..Item::new("reset", "Reset to the board's order")
            }));
        }
        entries
    }

    /// "Hidden lanes" and a row per hidden lane, when there are any.
    fn hidden_lane_entries(&self) -> Vec<Entry> {
        let Some(data) = self.data.as_ref() else {
            return Vec::new();
        };
        let hidden: Vec<String> = (self.layout().hidden.into_iter())
            .filter(|t| data.board.lanes.iter().any(|l| l.title() == t))
            .collect();
        if hidden.is_empty() {
            return Vec::new();
        }
        let mut entries = vec![Entry::Separator, Entry::Header("Hidden lanes".into())];
        entries.extend(hidden.into_iter().map(|title| {
            let lane = data.board.lanes.iter().find(|l| l.title() == title);
            Entry::Item(Item {
                dot: Some(swatch(lane.and_then(|l| l.color.as_deref()))),
                detail: Some("Show".into()),
                ..Item::new(format!("show:{title}"), title)
            })
        }));
        entries
    }

    fn view_entries(&self, id: &str) -> Vec<Entry> {
        let Some(view) = self.views.list.iter().find(|v| v.id == id) else {
            return Vec::new();
        };
        let pinned = self.pinned_view().as_deref() == Some(id);
        let mut entries = vec![
            Entry::Header(view.name.clone()),
            Entry::Item(Item {
                glyph: Some(if pinned { "pin-off" } else { "pin" }),
                ..Item::new(
                    "pin",
                    if pinned {
                        "Unpin: open on All"
                    } else {
                        "Pin as the default view"
                    },
                )
            }),
        ];
        if self.board_url().is_some() {
            entries.push(Entry::Item(Item {
                glyph: Some("external-link"),
                ..Item::new("open-monday", format!("Open in {}", self.provider.label()))
            }));
        }
        entries
    }

    fn sprint_entries(&self) -> Vec<Entry> {
        let Some(data) = self.data.as_ref() else {
            return Vec::new();
        };
        let current = self.current_sprint_id();
        let mut entries = vec![Entry::Header("Sprints".into())];
        entries.extend(data.sprints.iter().rev().map(|s| {
            Entry::Item(Item {
                detail: model::range_label(s),
                badge: Some((s.state.label().into(), state_color(s.state))),
                checked: current.as_deref() == Some(s.id.as_str()),
                ..Item::new(s.id.clone(), s.name.clone())
            })
        }));
        entries
    }

    fn filter_entries(&self) -> Vec<Entry> {
        let Some(data) = self.data.as_ref() else {
            return Vec::new();
        };
        let mut entries = Vec::new();
        let priorities = model::priorities(data.board.cards());
        if !priorities.is_empty() {
            entries.push(Entry::Header("Priority".into()));
            entries.extend(priorities.into_iter().map(|p| {
                Entry::Item(Item {
                    dot: Some(swatch(p.color.as_deref())),
                    checked: self.filters.priorities.contains(&p.label),
                    ..Item::new(format!("priority:{}", p.label), p.label)
                })
            }));
        }
        let kinds = model::kinds(data.board.cards());
        if !kinds.is_empty() {
            entries.push(Entry::Header("Type".into()));
            entries.extend(kinds.into_iter().map(|k| {
                Entry::Item(Item {
                    glyph: Some("dot"),
                    checked: self.filters.kinds.contains(&k),
                    ..Item::new(format!("kind:{k}"), k)
                })
            }));
        }
        if entries.is_empty() {
            entries.push(Entry::Header("No priorities or types on this board".into()));
        }
        if self.filters.narrowing() > 0 {
            entries.push(Entry::Separator);
            entries.push(Entry::Item(Item {
                glyph: Some("x"),
                ..Item::new("clear", "Clear filters")
            }));
        }
        entries
    }

    fn people_entries(&self) -> Vec<Entry> {
        let Some(data) = self.data.as_ref() else {
            return Vec::new();
        };
        let mut entries = vec![Entry::Header("Assignees".into())];
        entries.extend(model::people(data.board.cards()).into_iter().map(|p| {
            Entry::Item(Item {
                avatar: Some(p.name.clone()),
                detail: Some(p.cards.to_string()),
                checked: self.filters.people.contains(&p.name),
                ..Item::new(format!("person:{}", p.name), p.name)
            })
        }));
        entries
    }

    fn card_entries(&self, id: &str) -> Vec<Entry> {
        let Some(card) = self.card(id) else {
            return Vec::new();
        };
        let mut entries = vec![
            Entry::Item(Item {
                glyph: Some("panel-right"),
                ..Item::new("open", "Open details")
            }),
            Entry::Item(Item {
                glyph: Some("play"),
                ..Item::new("start", if self.linked(id) { "Continue" } else { "Start" })
            }),
            Entry::Item(Item {
                glyph: Some("kanban"),
                ..Item::new("send-kanban", "Send to my kanban…")
            }),
            Entry::Separator,
            Entry::Item(Item {
                glyph: Some("copy"),
                ..Item::new("copy-id", "Copy ID")
            }),
        ];
        if !card.url.is_empty() {
            entries.push(Entry::Item(Item {
                glyph: Some("copy"),
                ..Item::new("copy-link", "Copy link")
            }));
            entries.push(Entry::Item(Item {
                glyph: Some("external-link"),
                ..Item::new("open-monday", format!("Open in {}", self.provider.label()))
            }));
        }
        let in_board = self
            .data
            .as_ref()
            .is_some_and(|d| d.board.card(id).is_some());
        let has_backlog = (self.data.as_ref()).is_some_and(|d| d.source.backlog_board().is_some());
        if in_board && has_backlog {
            entries.push(Entry::Separator);
            entries.push(Entry::Item(Item {
                glyph: Some("archive"),
                ..Item::new("to-backlog", "Move to backlog")
            }));
        }
        if in_board {
            entries.push(Entry::Separator);
            entries.push(Entry::Item(Item {
                glyph: Some("trash"),
                ..Item::new("delete", "Delete card…")
            }));
        }
        entries
    }

    fn pick(&mut self, kind: Kind, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let keep_open = matches!(kind, Kind::Filter | Kind::People | Kind::HiddenLanes);
        if !keep_open {
            self.menu = None;
        }
        match kind {
            Kind::Sprint => self.choose_sprint(id, cx),
            Kind::Filter => {
                if id == "clear" {
                    let query = std::mem::take(&mut self.filters.query);
                    self.filters = model::Filters {
                        query,
                        ..Default::default()
                    };
                } else if let Some(p) = id.strip_prefix("priority:") {
                    model::Filters::toggle(&mut self.filters.priorities, p);
                } else if let Some(k) = id.strip_prefix("kind:") {
                    model::Filters::toggle(&mut self.filters.kinds, k);
                }
            }
            Kind::People => {
                if let Some(name) = id.strip_prefix("person:") {
                    model::Filters::toggle(&mut self.filters.people, name);
                }
            }
            Kind::Card(item) => self.card_action(&item, &id, window, cx),
            Kind::Lane(title) => match id.as_str() {
                "left" => self.nudge_lane(&title, -1, cx),
                "right" => self.nudge_lane(&title, 1, cx),
                "fold" => self.toggle_lane(title, cx),
                "hide" => self.hide_lane(&title, true, cx),
                "reset" => self.reset_lanes(cx),
                other => {
                    if let Some(lane) = other.strip_prefix("show:") {
                        self.hide_lane(lane, false, cx);
                    }
                }
            },
            Kind::HiddenLanes => {
                if let Some(lane) = id.strip_prefix("show:") {
                    self.hide_lane(lane, false, cx);
                }
                if self.layout().hidden.is_empty() {
                    self.menu = None;
                }
            }
            Kind::View(view) => match id.as_str() {
                "pin" => self.toggle_pin(&view, cx),
                "open-monday" => {
                    if let Some(url) = self.board_url() {
                        cx.open_url(&format!("{url}/views/{view}"));
                    }
                }
                _ => {}
            },
        }
        cx.notify();
    }

    fn card_action(
        &mut self,
        item: &str,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(card) = self.card(item).cloned() else {
            return;
        };
        match action {
            "open" => self.open_detail(card.id, window, cx),
            "start" => self.start(&card.id, cx),
            "copy-id" => cx.write_to_clipboard(ClipboardItem::new_string(card.id)),
            "copy-link" => cx.write_to_clipboard(ClipboardItem::new_string(card.url)),
            "open-monday" => cx.open_url(&card.url),
            "to-backlog" => self.move_to_backlog(&card.id, cx),
            "send-kanban" => self.send_to_kanban(&card, cx),
            // The drawer asks before the card goes.
            "delete" => self.open_detail_to_delete(card.id, window, cx),
            _ => {}
        }
    }
}

/// An initials circle in the name's colour.
pub(super) fn avatar(name: &str, side: f32) -> gpui::Div {
    let hue = model::avatar_hue(name);
    let (fill, ink) = if is_light() {
        (hsla(hue, 0.55, 0.88, 1.), hsla(hue, 0.6, 0.3, 1.))
    } else {
        (hsla(hue, 0.4, 0.3, 1.), hsla(hue, 0.7, 0.85, 1.))
    };
    div()
        .size(px(side))
        .flex_shrink_0()
        .rounded_full()
        .bg(fill)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px((side * 0.42).max(8.)))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(ink)
        .child(model::initials(name))
}

/// The open menu, if any.
pub(super) fn menu(
    view: &mut SprintBoardView,
    cx: &mut Context<SprintBoardView>,
) -> Option<AnyElement> {
    let open = view.menu.as_ref()?;
    let kind = open.kind.clone();
    let anchor = view.anchor(open);
    let entries = view.entries(&kind);
    let width = match kind {
        Kind::Sprint => 340.,
        Kind::Card(_) | Kind::Lane(_) | Kind::View(_) => 236.,
        _ => 260.,
    };
    let pick = cx.weak_entity();
    let dismiss = cx.weak_entity();
    Some(list(
        anchor,
        width,
        entries,
        Rc::new(move |id, window, cx| {
            let _ = pick.update(cx, |this, cx| this.pick(kind.clone(), id, window, cx));
        }),
        move |_, cx| {
            let _ = dismiss.update(cx, |this, cx| {
                this.menu = None;
                cx.notify();
            });
        },
    ))
}

/// A menu of `entries` against `anchor`; a row's click calls `on_pick`
/// with its id.
pub(super) fn list(
    anchor: Anchor,
    width: f32,
    entries: Vec<Entry>,
    on_pick: OnPick,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let rows: Vec<AnyElement> = entries
        .into_iter()
        .enumerate()
        .map(|(ix, entry)| match entry {
            Entry::Header(text) => div()
                .px_2()
                .pt(px(8.))
                .pb(px(4.))
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(content(0.42))
                .child(text)
                .into_any_element(),
            Entry::Separator => div()
                .my_1()
                .mx_1()
                .h(px(1.))
                .bg(content(0.07))
                .into_any_element(),
            Entry::Item(item) => row(ix, item, on_pick.clone()),
        })
        .collect();
    popover("sprint-menu", anchor)
        .width(width)
        .max_height(420.)
        .on_dismiss(on_dismiss)
        .child(
            div()
                .id("sprint-menu-body")
                .debug_selector(|| "sprint-menu".into())
                .role(Role::Menu)
                .p_1()
                .flex()
                .flex_col()
                .overflow_y_scroll()
                .children(rows),
        )
        .into_any_element()
}

fn row(ix: usize, item: Item, on_pick: OnPick) -> AnyElement {
    let selector = format!("sprint-menu-{}", item.id);
    let id = item.id.clone();
    // A detail sits under the label beside a badge, else at the row's end.
    let trailing = item.detail.clone().filter(|_| item.badge.is_none());
    div()
        .id(("sprint-menu-row", ix))
        .debug_selector(move || selector.clone())
        .role(Role::MenuItem)
        .aria_label(SharedString::from(item.label.clone()))
        .min_h(px(30.))
        .px_2()
        .py(px(4.))
        .rounded(px(7.))
        .flex()
        .items_center()
        .gap_2()
        .text_size(px(13.))
        .cursor_pointer()
        .hover(|s| s.bg(content(0.07)))
        .when(item.checked, |d| d.bg(content(0.05)))
        .when_some(item.dot, |d, color| {
            d.child(div().size(px(8.)).rounded_full().flex_shrink_0().bg(color))
        })
        .when_some(item.glyph, |d, glyph| d.child(icon(glyph, 14.)))
        .when_some(item.avatar, |d, name| d.child(avatar(&name, 18.)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().truncate().child(item.label))
                .when_some(item.detail.filter(|_| item.badge.is_some()), |d, detail| {
                    d.child(
                        div()
                            .text_size(px(11.))
                            .text_color(content(0.48))
                            .child(detail),
                    )
                }),
        )
        .when_some(trailing, |d, text| {
            d.child(
                div()
                    .text_size(px(11.))
                    .text_color(content(0.42))
                    .child(text),
            )
        })
        .when_some(item.badge, |d, (text, color)| d.child(pill(text, color)))
        .when(item.checked, |d| {
            d.child(icon("check", 13.).text_color(accent_color()))
        })
        .on_click(move |_, window, cx| on_pick(id.clone(), window, cx))
        .into_any_element()
}

/// A small rounded label tinted with `color`.
pub(super) fn pill(text: impl Into<SharedString>, color: Hsla) -> gpui::Div {
    div()
        .flex_shrink_0()
        .h(px(18.))
        .px(px(7.))
        .rounded_full()
        .bg(color.opacity(0.14))
        .flex()
        .items_center()
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(if is_light() {
            color.opacity(1.)
        } else {
            color.opacity(0.95)
        })
        .child(text.into())
}
