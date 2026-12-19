//! One card on the board or in the backlog: its ID, title, priority,
//! type and epic, due date, subitems, points and people, a glyph when a
//! chat works on it, and what follows the pointer while it is dragged.
use super::{SprintBoardView, menus, model};
use crate::{monday_color::swatch, theme::*};
use gpui::{
    AnyElement, BoxShadow, ClickEvent, Context, CursorStyle, FontWeight, Hsla, MouseButton,
    MouseDownEvent, Pixels, Role, SharedString, Window, div, prelude::*, px,
};
use socode_core::integrations::sprint::Card;

/// Cards, their placeholders and empty cells share one radius.
pub(super) const RADIUS: f32 = 10.;

/// What follows the pointer while a card is dragged.
#[derive(Clone)]
pub(super) struct DraggedCard {
    pub id: String,
    pub title: String,
    /// It comes from the backlog panel, not a lane.
    pub from_backlog: bool,
    pub width: Pixels,
}

impl gpui::Render for DraggedCard {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(self.width)
            .px_3()
            .py(px(10.))
            .rounded(px(RADIUS))
            .border_1()
            .border_color(accent_color().opacity(0.6))
            .bg(floating_fill())
            .shadow(lifted(true))
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(13.))
            .text_color(content(0.95))
            .child(icon("grip-vertical", 12.).text_color(content(0.4)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(self.title.clone()),
            )
    }
}

/// A card's fill: white paper in light themes, a lighter pane in dark ones.
pub(super) fn fill(hovered: bool) -> Hsla {
    if is_light() {
        floating_fill()
    } else {
        content(if hovered { 0.085 } else { 0.06 })
    }
}

/// The soft shadow under a card; deeper when it lifts.
pub(super) fn lifted(up: bool) -> Vec<BoxShadow> {
    let light = is_light();
    let (y, blur, alpha) = match (up, light) {
        (true, true) => (6., 16., 0.1),
        (true, false) => (6., 18., 0.35),
        (false, true) => (1., 2., 0.05),
        (false, false) => (1., 2., 0.2),
    };
    vec![
        BoxShadow::new(px(0.), px(y), black(alpha))
            .blur_radius(px(blur))
            .spread_radius(px(if up { -4. } else { 0. })),
    ]
}

/// A quiet outlined label: a type, an epic.
pub(super) fn tag(text: String) -> gpui::Div {
    div()
        .max_w(px(150.))
        .h(px(20.))
        .px(px(6.))
        .rounded(px(6.))
        .bg(content(0.05))
        .flex()
        .items_center()
        .text_size(px(11.))
        .text_color(content(0.62))
        .child(div().truncate().child(text))
}

/// A priority label tinted with its colour.
pub(super) fn priority_chip(label: String, color: Option<&str>) -> gpui::Div {
    let tint = swatch(color);
    div()
        .max_w(px(130.))
        .h(px(20.))
        .px(px(6.))
        .rounded(px(6.))
        .bg(tint.opacity(if is_light() { 0.16 } else { 0.18 }))
        .flex()
        .items_center()
        .gap(px(5.))
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(content(0.8))
        .child(div().size(px(6.)).rounded_full().flex_shrink_0().bg(tint))
        .child(div().truncate().child(label))
}

/// Up to three overlapping avatars, then "+n".
pub(super) fn facepile(names: &[String], side: f32, ring: Hsla) -> gpui::Div {
    let shown = names.len().min(3);
    div()
        .flex()
        .items_center()
        .children(names.iter().take(shown).enumerate().map(|(ix, name)| {
            menus::avatar(name, side)
                .border_2()
                .border_color(ring)
                .when(ix > 0, |d| d.ml(px(-side * 0.32)))
        }))
        .when(names.len() > shown, |d| {
            d.child(
                div()
                    .ml(px(3.))
                    .text_size(px(10.5))
                    .text_color(content(0.5))
                    .child(format!("+{}", names.len() - shown)),
            )
        })
}

fn meta(glyph: &'static str, text: String, color: Hsla) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(3.))
        .text_size(px(11.))
        .text_color(color)
        .child(icon(glyph, 11.).text_color(color))
        .child(text)
}

pub(super) fn card(
    view: &mut SprintBoardView,
    card: &Card,
    from_backlog: bool,
    cx: &mut Context<SprintBoardView>,
) -> AnyElement {
    let id = card.id.clone();
    let shown_id = card.display_id();
    let slot = view.slots.entry(id.clone()).or_default().clone();
    let hovered = view.hovered.as_deref() == Some(id.as_str());
    let selected = view.selected.as_deref() == Some(id.as_str());
    let linked = view.linked(&id);
    let today = super::today();
    let width = slot.get().map_or(px(260.), |b| b.size.width);
    let dragged = DraggedCard {
        id: id.clone(),
        title: card.title.clone(),
        from_backlog,
        width,
    };
    let accent = accent_color();
    let ring = fill(hovered);
    let mut shadows = lifted(hovered);
    if selected {
        shadows.push(BoxShadow::new(px(0.), px(0.), accent.opacity(0.28)).spread_radius(px(3.)));
    }
    let tags: Vec<String> = card
        .kind
        .iter()
        .chain(&card.epic)
        .take(2)
        .cloned()
        .collect();
    let has_tags = card.priority.is_some() || !tags.is_empty();
    let overdue = card.overdue(today);
    let (hover_id, open_id, menu_id) = (id.clone(), id.clone(), id.clone());
    div()
        .id(SharedString::from(format!("sprint-card-{id}")))
        .debug_selector({
            let id = id.clone();
            move || format!("sprint-card-{id}")
        })
        .role(Role::ListItem)
        .aria_label(SharedString::from(card.title.clone()))
        .aria_selected(selected)
        .relative()
        .flex_shrink_0()
        .px_3()
        .py(px(10.))
        .rounded(px(RADIUS))
        .border_1()
        .border_color(if selected {
            accent.opacity(0.85)
        } else if hovered {
            content(0.14)
        } else {
            content(if is_light() { 0.09 } else { 0.06 })
        })
        .bg(fill(hovered))
        .shadow(shadows)
        .cursor(CursorStyle::PointingHand)
        .flex()
        .flex_col()
        .gap_2()
        .child(slot.probe())
        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            if *hovered {
                this.hovered = Some(hover_id.clone());
            } else if this.hovered.as_ref() == Some(&hover_id) {
                this.hovered = None;
            }
            cx.notify();
        }))
        .on_drag(dragged, |card, _, _, cx| cx.new(|_| card.clone()))
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            this.open_detail(open_id.clone(), window, cx)
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                this.selected = Some(menu_id.clone());
                this.open_menu_at(menus::Kind::Card(menu_id.clone()), event.position, cx);
                cx.stop_propagation();
            }),
        )
        .child(
            div()
                .h(px(18.))
                .flex()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(crate::fonts::mono())
                        .text_size(px(11.))
                        .text_color(content(0.42))
                        .child(shown_id),
                )
                .child(div().flex_1())
                .when(linked, |d| {
                    d.child(
                        div()
                            .debug_selector({
                                let id = id.clone();
                                move || format!("sprint-card-linked-{id}")
                            })
                            .size(px(18.))
                            .rounded(px(6.))
                            .bg(accent.opacity(0.14))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("git-branch", 11.).text_color(accent)),
                    )
                })
                .when_some(card.points, |d, points| {
                    d.child(
                        div()
                            .min_w(px(20.))
                            .h(px(18.))
                            .px(px(6.))
                            .rounded_full()
                            .bg(content(0.07))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(content(0.72))
                            .child(model::points_label(points)),
                    )
                }),
        )
        .child(
            div()
                .text_size(px(13.))
                .line_height(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(content(if card.done { 0.55 } else { 0.92 }))
                .line_clamp(2)
                .child(card.title.clone()),
        )
        .when(has_tags, |d| {
            d.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .when_some(card.priority.clone(), |d, p| {
                        d.child(priority_chip(p.label, p.color.as_deref()))
                    })
                    .children(tags.into_iter().map(tag)),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .h(px(20.))
                .when_some(card.due, |d, due| {
                    let color = if overdue {
                        gpui::rgb(0xe2445c).into()
                    } else {
                        content(0.5)
                    };
                    d.child(meta("clock", model::short_date(due), color))
                })
                .when(card.subitems > 0, |d| {
                    d.child(meta("list-bullet", card.subitems.to_string(), content(0.5)))
                })
                .child(div().flex_1())
                .child(facepile(&card.people, 20., ring)),
        )
        .into_any_element()
}
