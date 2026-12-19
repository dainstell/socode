//! The Sprint board's drawer: a hosted [`CardDetail`] for the open card.
//! The board hands it the card and what it knows ([`Facts`]) each time it
//! draws, and performs its edits here: the board changes first (a status
//! moves the card to its lane) and goes back, with a note, when monday.com
//! refuses.
use super::{
    Event, SprintBoardView, Undo,
    card_detail::{self, CardDetail, Edit, Facts, StatusChoice},
    model,
};
use gpui::{AnyElement, AppContext, Context, Entity, IntoElement, Subscription, Window};
use socode_core::integrations::{
    Role as ColumnRole, TrackerError,
    sprint::{Card, SprintTracker, Tag},
};

/// The open drawer.
pub(super) struct Detail {
    pub item: String,
    pub view: Entity<CardDetail>,
    _events: Subscription,
}

impl SprintBoardView {
    /// Opens card `id`'s drawer, which asks monday.com for the rest of it.
    pub(super) fn open_detail(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.card(&id).cloned() else {
            return;
        };
        self.selected = Some(id.clone());
        self.menu = None;
        let facts = self.detail_facts(&card);
        let view = cx.new(|cx| CardDetail::hosted(card, facts, cx));
        let events = cx.subscribe_in(&view, window, Self::on_detail_event);
        self.detail = Some(Detail {
            item: id,
            view,
            _events: events,
        });
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Opens card `id`'s drawer on its delete question.
    pub(super) fn open_detail_to_delete(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_detail(id, window, cx);
        if let Some(detail) = &self.detail {
            detail
                .view
                .update(cx, |view, cx| view.ask_to_delete(window, cx));
        }
    }

    fn on_detail_event(
        &mut self,
        _: &Entity<CardDetail>,
        event: &card_detail::Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            card_detail::Event::Close => {
                self.detail = None;
                window.focus(&self.focus, cx);
                cx.notify();
            }
            card_detail::Event::StartCard { item_id, board_id } => cx.emit(Event::StartCard {
                item_id: item_id.clone(),
                board_id: board_id.clone(),
            }),
            card_detail::Event::Edit { item_id, edit } => {
                self.apply_edit(item_id, edit.clone(), cx)
            }
            card_detail::Event::Notice(text) => self.toast(text.clone(), cx),
            // A rename the drawer made: the board's card follows.
            card_detail::Event::Changed { card, .. } => {
                if let Some(data) = self.data.as_mut() {
                    model::replace_card(&mut data.board, (**card).clone());
                    cx.notify();
                }
            }
            card_detail::Event::Delete { item_id } => {
                self.detail = None;
                self.delete_card(item_id, cx);
                window.focus(&self.focus, cx);
            }
        }
    }

    /// An edit made in the drawer, on the board.
    fn apply_edit(&mut self, id: &str, edit: Edit, cx: &mut Context<Self>) {
        match edit {
            Edit::Status(label) => {
                let lane = (self.data.as_ref())
                    .and_then(|d| d.board.lanes.iter().position(|l| l.label == label));
                if let Some(lane) = lane {
                    self.set_status(id, lane, None, cx);
                }
            }
            Edit::Priority(label) => self.set_priority(id, label, cx),
            Edit::Person { id: person, name } => self.toggle_person(id, person, name, cx),
            Edit::Points(points) => self.set_points(id, points, cx),
            Edit::Due(due) => self.set_due(id, due, cx),
        }
    }

    /// What the drawer shows besides the card: the lanes as statuses (in
    /// the order shown), priorities, people on the board, the user, the
    /// chats on the card and the sprint.
    pub(super) fn detail_facts(&self, card: &Card) -> Facts {
        let Some(data) = self.data.as_ref() else {
            return Facts {
                me: self.account.clone(),
                links: self.links.links(&card.id).to_vec(),
                ..Default::default()
            };
        };
        let lanes = &data.board.lanes;
        let priority_is_status = (data.board.roles.get(ColumnRole::Priority))
            .and_then(|c| self.schema.as_ref().and_then(|s| s.column(c)))
            .is_some_and(|c| c.kind == "status");
        Facts {
            sprint: data.board.sprint.as_ref().map(|s| s.name.clone()),
            statuses: (self.layout().arrange(lanes).into_iter())
                .map(|ix| StatusChoice {
                    label: lanes[ix].label.clone(),
                    color: lanes[ix].color.clone(),
                    done: lanes[ix].done,
                })
                .collect(),
            priorities: self.priority_options(),
            people: model::people(data.board.cards()),
            me: self.account.clone(),
            links: self.links.links(&card.id).to_vec(),
            roles: data.board.roles.clone(),
            priority_is_status,
        }
    }

    /// Keeps the open drawer's card and facts current; called while
    /// drawing, so it draws what the board shows.
    pub(super) fn drawer(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let detail = self.detail.as_ref()?;
        let card = self.card(&detail.item)?.clone();
        let facts = self.detail_facts(&card);
        let view = detail.view.clone();
        view.update(cx, |view, _| view.set_facts(card, facts));
        Some(view.into_any_element())
    }

    pub(super) fn start(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(card) = self.card(id) {
            cx.emit(Event::StartCard {
                item_id: card.id.clone(),
                board_id: card.board_id.clone(),
            });
        }
    }

    /// Puts an edited copy of a card where the card is (board or backlog).
    pub(super) fn patch_card(&mut self, card: Card) {
        if let Some(data) = self.data.as_mut()
            && data.board.card(&card.id).is_some()
        {
            model::replace_card(&mut data.board, card);
        } else if let Some(slot) =
            (self.backlog.as_mut()).and_then(|b| b.iter_mut().find(|c| c.id == card.id))
        {
            *slot = card;
        }
    }

    /// Edits card `id` with `change` at once and `op` in the tracker.
    fn edit(
        &mut self,
        id: &str,
        what: &'static str,
        change: impl FnOnce(&mut Card),
        op: impl FnOnce(&dyn SprintTracker, &Card) -> Result<(), TrackerError> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(old) = self.card(id).cloned() else {
            return;
        };
        let mut new = old.clone();
        change(&mut new);
        self.patch_card(new.clone());
        self.write(what, Undo::Card(old), move |client, _| op(client, &new), cx);
    }

    /// A role's column on the cards' board, or a note that it has none.
    fn column(
        &mut self,
        role: socode_core::integrations::Role,
        what: &str,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let column = (self.data.as_ref()).and_then(|d| d.board.roles.get(role).map(str::to_owned));
        if column.is_none() {
            self.toast(format!("This board has no {what} column."), cx);
        }
        column
    }

    /// Moves card `id` into lane `lane` (at `index`, else its end) and sets
    /// its status there. A move within the lane only reorders.
    pub(super) fn set_status(
        &mut self,
        id: &str,
        lane: usize,
        index: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(data) = self.data.as_mut() else {
            return;
        };
        let Some(column) = data.board.status_column.clone() else {
            self.toast(
                "This board has no status column to move cards with.".into(),
                cx,
            );
            return;
        };
        let Some(target) = data.board.lanes.get(lane) else {
            return;
        };
        let label = target.label.clone();
        let index = index.unwrap_or(target.cards.len());
        let Some(moved) = model::move_card(&mut data.board, id, lane, index) else {
            return;
        };
        if moved.lane == lane {
            cx.notify();
            return;
        }
        let (board, item) = (moved.card.board_id.clone(), id.to_owned());
        self.write(
            "Moving the card",
            Undo::Move(moved),
            move |client, _| match label {
                Some(label) => client.set_status(&board, &item, &column, &label),
                None => client.set_value(&board, &item, &column, ""),
            },
            cx,
        );
    }

    /// The priority labels a card can take: the column's, else those seen.
    pub(super) fn priority_options(&self) -> Vec<Tag> {
        let Some(data) = self.data.as_ref() else {
            return Vec::new();
        };
        let column = data.board.roles.get(ColumnRole::Priority);
        let from_schema: Vec<Tag> = (self.schema.as_ref().zip(column))
            .map(|(schema, column)| {
                schema
                    .status_options(column)
                    .iter()
                    .map(|o| Tag {
                        label: o.label.clone(),
                        color: o.color.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        if from_schema.is_empty() {
            model::priorities(data.board.cards())
        } else {
            from_schema
        }
    }

    pub(super) fn set_priority(&mut self, id: &str, label: String, cx: &mut Context<Self>) {
        let Some(column) = self.column(ColumnRole::Priority, "priority", cx) else {
            return;
        };
        let tag = (self.priority_options().into_iter())
            .find(|t| t.label == label)
            .unwrap_or(Tag {
                label: label.clone(),
                color: None,
            });
        let status = (self.schema.as_ref())
            .and_then(|s| s.column(&column))
            .is_some_and(|c| c.kind == "status");
        self.edit(
            id,
            "Changing the priority",
            |card| card.priority = Some(tag),
            move |client, card| {
                if status {
                    client.set_status(&card.board_id, &card.id, &column, &label)
                } else {
                    client.set_value(&card.board_id, &card.id, &column, &label)
                }
            },
            cx,
        );
    }

    /// Adds or takes off `person` (a monday user id) on card `id`.
    pub(super) fn toggle_person(
        &mut self,
        id: &str,
        person: String,
        name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(column) = self.column(ColumnRole::People, "people", cx) else {
            return;
        };
        self.edit(
            id,
            "Changing the assignees",
            move |card| card.toggle_person(&person, &name),
            move |client, card| {
                client.set_people(&card.board_id, &card.id, &column, &card.people_ids)
            },
            cx,
        );
    }

    pub(super) fn set_points(&mut self, id: &str, points: Option<f64>, cx: &mut Context<Self>) {
        if self.card(id).is_some_and(|c| c.points == points) {
            return;
        }
        let Some(column) = self.column(ColumnRole::Points, "points", cx) else {
            return;
        };
        self.edit(
            id,
            "Changing the points",
            |card| card.points = points,
            move |client, card| client.set_number(&card.board_id, &card.id, &column, points),
            cx,
        );
    }

    pub(super) fn set_due(
        &mut self,
        id: &str,
        due: Option<chrono::NaiveDate>,
        cx: &mut Context<Self>,
    ) {
        if self.card(id).is_some_and(|c| c.due == due) {
            return;
        }
        let Some(column) = self.column(ColumnRole::Due, "due date", cx) else {
            return;
        };
        self.edit(
            id,
            "Changing the due date",
            |card| card.due = due,
            move |client, card| client.set_date(&card.board_id, &card.id, &column, due),
            cx,
        );
    }
}
