//! The backlog panel beside the lanes: cards waiting for a sprint (the
//! backlog board's, or the Tasks board's without a sprint). Cards drag
//! from it into a lane and from the lanes onto it; both move the item in
//! the tracker (`SprintTracker::move_to_sprint`).
use super::{SprintBoardView, Undo, card, lanes, model};
use crate::theme::*;
use gpui::{AnyElement, Context, DragMoveEvent, FontWeight, Role, div, prelude::*, px};
use socode_core::integrations::sprint;

pub(super) const WIDTH: f32 = 300.;

impl SprintBoardView {
    /// Takes card `id` off the sprint into the backlog.
    pub(super) fn move_to_backlog(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(data) = self.data.as_mut() else {
            return;
        };
        if data.source.backlog_board().is_none() {
            self.toast("This sprint source has no backlog board.".into(), cx);
            return;
        }
        let source = data.source.clone();
        let Some(moved) = model::take_card(&mut data.board, id) else {
            return;
        };
        self.backlog
            .get_or_insert_with(Vec::new)
            .insert(0, moved.card.clone());
        let item = id.to_owned();
        self.write(
            "Moving the card to the backlog",
            Undo::ToBacklog(moved),
            move |client, cache| sprint::move_card(client, cache, &source, &item, None),
            cx,
        );
    }

    /// Moves backlog card `id` into the sprint on screen, in lane `lane`
    /// (at `index`, else its end), setting the lane's status when it differs.
    pub(super) fn move_from_backlog(
        &mut self,
        id: &str,
        lane: usize,
        index: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = (self.backlog.as_ref()).and_then(|b| b.iter().position(|c| c.id == id))
        else {
            return;
        };
        let Some(data) = self.data.as_mut() else {
            return;
        };
        let Some(target) = data.board.sprint.clone() else {
            self.toast(
                "There is no sprint on screen to move the card into.".into(),
                cx,
            );
            return;
        };
        let Some(label) = data.board.lanes.get(lane).map(|l| l.label.clone()) else {
            return;
        };
        let card = self
            .backlog
            .as_mut()
            .map(|b| b.remove(at))
            .expect("found above");
        let before = card.status.as_ref().map(|s| s.label.clone());
        let column = data.board.status_column.clone().filter(|_| before != label);
        let (source, board) = (data.source.clone(), data.board.board_id.clone());
        model::put_card(
            &mut data.board,
            card.clone(),
            lane,
            index.unwrap_or(usize::MAX),
        );
        let item = id.to_owned();
        self.write(
            "Moving the card into the sprint",
            Undo::FromBacklog { card, index: at },
            move |client, cache| {
                sprint::move_card(client, cache, &source, &item, Some(&target))?;
                match (column, label) {
                    (Some(column), Some(label)) => {
                        client.set_status(&board, &item, &column, &label)
                    }
                    (Some(column), None) => client.set_value(&board, &item, &column, ""),
                    (None, _) => Ok(()),
                }
            },
            cx,
        );
    }
}

fn note(text: String) -> AnyElement {
    div()
        .px_2()
        .py_4()
        .text_center()
        .text_size(px(12.))
        .text_color(content(0.42))
        .child(text)
        .into_any_element()
}

/// The panel, at the board's left.
pub(super) fn panel(view: &mut SprintBoardView, cx: &mut Context<SprintBoardView>) -> AnyElement {
    let me = view.me().map(str::to_owned);
    let cards: Vec<_> = (view.backlog.iter().flatten())
        .filter(|c| view.filters.matches(c, me.as_deref()))
        .cloned()
        .collect();
    let total = view.backlog.as_ref().map_or(0, Vec::len);
    let over = view.drag.backlog_over;
    let body: Vec<AnyElement> = if let Some(error) = view
        .backlog_error
        .clone()
        .filter(|_| view.backlog.is_none())
    {
        vec![note(error)]
    } else if view.backlog.is_none() {
        vec![note("Loading the backlog…".into())]
    } else if cards.is_empty() {
        vec![note(if total == 0 {
            "The backlog is empty.".into()
        } else {
            "No backlog cards match the filters.".into()
        })]
    } else {
        cards
            .iter()
            .map(|c| card::card(view, c, true, cx))
            .collect()
    };
    div()
        .id("sprint-backlog")
        .debug_selector(|| "sprint-backlog".into())
        .role(Role::Complementary)
        .aria_label("Backlog")
        .w(px(WIDTH))
        .flex_shrink_0()
        .ml_5()
        .mb_5()
        .mt_1()
        .p_2()
        .rounded(px(lanes::LANE_RADIUS))
        .border_1()
        .border_color(if over {
            accent_color().opacity(0.5)
        } else {
            gpui::transparent_black()
        })
        .bg(if over {
            accent_color().opacity(0.06)
        } else {
            lanes::lane_fill()
        })
        .flex()
        .flex_col()
        .gap_1()
        .on_drag_move::<card::DraggedCard>(cx.listener(
            |this, event: &DragMoveEvent<card::DraggedCard>, _, cx| {
                let inside = event.bounds.contains(&event.event.position);
                if event.drag(cx).from_backlog {
                    return;
                }
                if inside != this.drag.backlog_over {
                    this.drag.backlog_over = inside;
                    if inside {
                        this.drag.target = None;
                        this.drag.dragging = Some(event.drag(cx).id.clone());
                    }
                    cx.notify();
                }
            },
        ))
        .on_drop(cx.listener(|this, dragged: &card::DraggedCard, _, cx| {
            let over = std::mem::take(&mut this.drag).backlog_over;
            if over && !dragged.from_backlog {
                this.move_to_backlog(&dragged.id, cx);
            }
            cx.notify();
        }))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .h(px(32.))
                .pl_2()
                .pr_1()
                .child(icon("archive", 13.).text_color(content(0.55)))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(content(0.9))
                        .child("Backlog"),
                )
                .child(
                    div()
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
                        .child(total.to_string()),
                )
                .child(div().flex_1())
                .child(
                    icon_button("sprint-backlog-close", "Close backlog", "x")
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_backlog(cx))),
                ),
        )
        .child(
            div()
                .px_2()
                .pb_1()
                .text_size(px(11.5))
                .line_height(px(16.))
                .text_color(content(0.45))
                .child("Drag a card into a lane to plan it for this sprint."),
        )
        .child(
            div()
                .id("sprint-backlog-cards")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_2()
                .pt_1()
                .pb_2()
                .children(body),
        )
        .into_any_element()
}
