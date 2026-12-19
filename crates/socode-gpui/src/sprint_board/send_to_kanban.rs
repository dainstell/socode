//! "Send to my kanban…" on a Sprint card (docs/native/sprint-board.md):
//! the card goes to one of the user's kanban notes, in a column they
//! choose, keeping its monday.com link. The board emits [`SendCard`]; the
//! shell opens a [`SendDialog`] over everything, which lists every
//! kanban note (all projects), offers "New kanban…", writes the note and
//! then turns into a small toast whose "Open" shows the note in Notes.
use super::SprintBoardView;
use crate::{
    input::{self, Input},
    modal,
    runtime::{Database, locked},
    theme::*,
};
use gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, Role, SharedString,
    Task, Window, div, prelude::*, px,
};
use socode_core::{
    integrations::sprint::Card,
    kanban::{Board, Column, KANBAN, TaskSource},
    notes::Note,
};
use std::time::Duration;

/// How long the confirmation stays.
const TOAST: Duration = Duration::from_secs(6);
/// The columns a card can be sent to.
const COLUMNS: [Column; 3] = [Column::Backlog, Column::ThisWeek, Column::Today];

/// A card on its way to a kanban note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SendCard {
    pub title: String,
    pub source: TaskSource,
}

impl SendCard {
    pub(crate) fn from_card(card: &Card) -> Self {
        Self {
            title: card.title.clone(),
            source: TaskSource {
                provider: card.provider.id().into(),
                item_id: card.id.clone(),
                board_id: card.board_id.clone(),
                url: card.url.clone(),
            },
        }
    }
}

impl EventEmitter<SendCard> for SprintBoardView {}

impl SprintBoardView {
    pub(super) fn send_to_kanban(&mut self, card: &Card, cx: &mut Context<Self>) {
        cx.emit(SendCard::from_card(card));
    }
}

/// A kanban note the card can go to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub id: String,
    pub title: String,
    pub project: Option<String>,
    /// The card is on it already.
    pub has_card: bool,
}

/// Every kanban note, newest first.
pub(crate) fn targets(store: &Database, source: &TaskSource) -> Result<Vec<Target>, String> {
    let store = locked(store)?;
    let languages = store.note_languages()?;
    let mut notes: Vec<Note> = (store.list_notes()?.into_iter())
        .filter(|note| languages.get(&note.id).is_some_and(|l| l == KANBAN))
        .collect();
    notes.sort_by_key(|note| std::cmp::Reverse(note.updated_at));
    Ok(notes
        .into_iter()
        .map(|note| Target {
            has_card: Board::parse(&note.body).from_source(source).is_some(),
            project: note.project_name(),
            id: note.id,
            title: note.title,
        })
        .collect())
}

/// Where the card goes: a kanban note, or a new one with this name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Destination {
    Note(String),
    New(String),
}

/// What sending did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Sent {
    Added { note: String, title: String },
    Already { note: String, title: String },
}

impl Sent {
    pub(crate) fn note(&self) -> &str {
        match self {
            Sent::Added { note, .. } | Sent::Already { note, .. } => note,
        }
    }

    pub(crate) fn text(&self) -> String {
        match self {
            Sent::Added { title, .. } => format!("Sent to {title}"),
            Sent::Already { title, .. } => format!("Already on {title}"),
        }
    }
}

/// Puts the card in `column` of the destination, once. A new kanban is
/// filed under `project`.
pub(crate) fn send(
    store: &Database,
    card: &SendCard,
    to: &Destination,
    column: Column,
    project: Option<String>,
) -> Result<Sent, String> {
    let store = locked(store)?;
    let now = socode_core::time::now_ms() as i64;
    let note = match to {
        Destination::Note(id) => store
            .get_note(id)?
            .ok_or_else(|| "That kanban note no longer exists.".to_owned())?,
        Destination::New(name) => {
            let note = store.create_note(project)?;
            store.set_note_language(&note.id, KANBAN)?;
            let mut upsert = note.upsert(false);
            upsert.title = match name.trim() {
                "" => "My kanban".into(),
                name => name.into(),
            };
            upsert.body = Board::default().to_json();
            store.upsert_note(&upsert)?
        }
    };
    let mut board = Board::parse(&note.body);
    if board.from_source(&card.source).is_some() {
        return Ok(Sent::Already {
            note: note.id,
            title: note.title,
        });
    }
    board.add_from_source(&card.title, card.source.clone(), column, now);
    let mut upsert = note.upsert(false);
    upsert.body = board.to_json();
    let saved = store.upsert_note(&upsert)?;
    Ok(Sent::Added {
        note: saved.id,
        title: saved.title,
    })
}

pub(crate) enum DialogEvent {
    /// A note was written; the Notes view should read it again.
    Sent(String),
    /// Show the note in Notes.
    Open(String),
    Close,
}

/// The picker, then the confirmation.
pub(crate) struct SendDialog {
    store: Database,
    card: SendCard,
    project: Option<String>,
    targets: Vec<Target>,
    column: Column,
    naming: bool,
    name: gpui::Entity<Input>,
    error: Option<String>,
    sent: Option<Sent>,
    focus: FocusHandle,
    _clear: Option<Task<()>>,
    _subscriptions: Vec<gpui::Subscription>,
}

impl EventEmitter<DialogEvent> for SendDialog {}

impl Focusable for SendDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SendDialog {
    pub(crate) fn new(
        store: Database,
        card: SendCard,
        project: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| {
            let mut input = Input::field("Kanban name", "My kanban", content(0.35), cx);
            input.set_font_size(13.);
            input
        });
        let subscriptions =
            vec![cx.subscribe(&name, |this, _, _: &input::Submitted, cx| this.create(cx))];
        let (targets, error) = match targets(&store, &card.source) {
            Ok(targets) => (targets, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        Self {
            store,
            card,
            project: project.filter(|p| !p.trim().is_empty()),
            naming: targets.is_empty(),
            targets,
            column: Column::Backlog,
            name,
            error,
            sent: None,
            focus: cx.focus_handle(),
            _clear: None,
            _subscriptions: subscriptions,
        }
    }

    /// Picking is over and the confirmation shows.
    pub(crate) fn done(&self) -> bool {
        self.sent.is_some()
    }

    #[cfg(test)]
    pub(crate) fn sent(&self) -> Option<&Sent> {
        self.sent.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn targets(&self) -> &[Target] {
        &self.targets
    }

    pub(crate) fn set_column(&mut self, column: Column, cx: &mut Context<Self>) {
        self.column = column;
        cx.notify();
    }

    /// Sends the card to `to`; the dialog becomes the confirmation.
    pub(crate) fn send_to(&mut self, to: Destination, cx: &mut Context<Self>) {
        match send(
            &self.store,
            &self.card,
            &to,
            self.column,
            self.project.clone(),
        ) {
            Ok(sent) => {
                cx.emit(DialogEvent::Sent(sent.note().to_owned()));
                self.sent = Some(sent);
                self.error = None;
                self._clear = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(TOAST).await;
                    let _ = this.update(cx, |_, cx| cx.emit(DialogEvent::Close));
                }));
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).content.to_string();
        self.send_to(Destination::New(name), cx);
    }

    fn column_button(&self, column: Column, cx: &mut Context<Self>) -> AnyElement {
        let on = self.column == column;
        div()
            .id(SharedString::from(format!(
                "send-kanban-column-{}",
                column.id()
            )))
            .debug_selector(move || format!("send-kanban-column-{}", column.id()))
            .role(Role::Tab)
            .aria_label(column.label())
            .aria_selected(on)
            .flex_1()
            .h(px(26.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.))
            .cursor_pointer()
            .text_color(content(if on { 1. } else { 0.55 }))
            .when(on, |d| d.bg(content(0.1)).font_weight(FontWeight::MEDIUM))
            .hover(|s| s.text_color(content(1.)))
            .child(column.label())
            .on_click(cx.listener(move |this, _, _, cx| this.set_column(column, cx)))
            .into_any_element()
    }

    fn target_row(&self, ix: usize, target: &Target, cx: &mut Context<Self>) -> AnyElement {
        let id = target.id.clone();
        let detail = if target.has_card {
            Some("Already here".to_owned())
        } else {
            target.project.clone()
        };
        div()
            .id(("send-kanban-target", ix))
            .debug_selector({
                let id = id.clone();
                move || format!("send-kanban-target-{id}")
            })
            .role(Role::Button)
            .aria_label(SharedString::from(target.title.clone()))
            .min_h(px(32.))
            .px_2()
            .rounded(px(7.))
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(13.))
            .cursor_pointer()
            .hover(|s| s.bg(content(0.07)))
            .child(icon("kanban", 14.).text_color(content(0.6)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(target.title.clone()),
            )
            .when_some(detail, |d, text| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.))
                        .text_color(content(0.42))
                        .child(text),
                )
            })
            .on_click(
                cx.listener(move |this, _, _, cx| this.send_to(Destination::Note(id.clone()), cx)),
            )
            .into_any_element()
    }

    fn picker(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let rows: Vec<AnyElement> = (self.targets.clone().iter().enumerate())
            .map(|(ix, target)| self.target_row(ix, target, cx))
            .collect();
        let columns: Vec<AnyElement> = COLUMNS
            .iter()
            .map(|column| self.column_button(*column, cx))
            .collect();
        let new_row = if self.naming {
            div()
                .mt_1()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .h(px(32.))
                        .px_2()
                        .rounded(px(8.))
                        .bg(content(0.04))
                        .flex()
                        .items_center()
                        .child(self.name.clone()),
                )
                .child(
                    modal::primary_button("send-kanban-create", "Create")
                        .debug_selector(|| "send-kanban-create".into())
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
                )
                .into_any_element()
        } else {
            div()
                .id("send-kanban-new")
                .debug_selector(|| "send-kanban-new".into())
                .role(Role::Button)
                .aria_label("New kanban…")
                .min_h(px(32.))
                .px_2()
                .rounded(px(7.))
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(13.))
                .text_color(content(0.7))
                .cursor_pointer()
                .hover(|s| s.bg(content(0.07)).text_color(content(1.)))
                .child(icon("plus", 14.))
                .child("New kanban…")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.naming = true;
                    window.focus(&this.name.focus_handle(cx), cx);
                    cx.notify();
                }))
                .into_any_element()
        };
        let weak = cx.weak_entity();
        modal::overlay(
            "send-kanban",
            modal::card()
                .w(px(420.))
                .debug_selector(|| "send-kanban-dialog".into())
                .child(
                    modal::card_body()
                        .gap(px(12.))
                        .child(modal::title("Send to my kanban"))
                        .child(modal::body(self.card.title.clone()))
                        .child(
                            div()
                                .p(px(3.))
                                .rounded(px(9.))
                                .bg(content(0.04))
                                .flex()
                                .gap(px(2.))
                                .children(columns),
                        )
                        .child(
                            div()
                                .id("send-kanban-targets")
                                .max_h(px(260.))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .when(self.targets.is_empty(), |d| {
                                    d.child(modal::body("No kanban notes yet."))
                                })
                                .children(rows)
                                .child(new_row),
                        )
                        .when_some(self.error.clone(), |d, error| {
                            d.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(modal::danger(1.))
                                    .child(error),
                            )
                        })
                        .child(
                            modal::actions().mt(px(4.)).child(
                                modal::ghost_button("send-kanban-cancel", "Cancel")
                                    .cursor_pointer()
                                    .on_click(
                                        cx.listener(|_, _, _, cx| cx.emit(DialogEvent::Close)),
                                    ),
                            ),
                        ),
                ),
            move |_, cx| {
                let _ = weak.update(cx, |_, cx| cx.emit(DialogEvent::Close));
            },
        )
        .into_any_element()
    }

    fn toast(&self, sent: &Sent, cx: &mut Context<Self>) -> AnyElement {
        let note = sent.note().to_owned();
        div()
            .id("send-kanban-toast")
            .debug_selector(|| "send-kanban-toast".into())
            .role(Role::Status)
            .occlude()
            .h(px(40.))
            .pl(px(14.))
            .pr(px(6.))
            .rounded(px(10.))
            .border_1()
            .border_color(content(0.1))
            .bg(floating_fill())
            .shadow_lg()
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(13.))
            .child(icon("kanban", 14.).text_color(content(0.6)))
            .child(div().max_w(px(320.)).truncate().child(sent.text()))
            .child(
                div()
                    .id("send-kanban-open")
                    .debug_selector(|| "send-kanban-open".into())
                    .role(Role::Button)
                    .aria_label("Open")
                    .h(px(28.))
                    .px(px(10.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .hover(|s| s.bg(content(0.08)))
                    .child("Open")
                    .on_click(
                        cx.listener(move |_, _, _, cx| cx.emit(DialogEvent::Open(note.clone()))),
                    ),
            )
            .child(
                icon_button("send-kanban-dismiss", "Dismiss", "close")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(DialogEvent::Close))),
            )
            .into_any_element()
    }
}

impl gpui::Render for SendDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.sent.clone() {
            Some(sent) => self.toast(&sent, cx),
            None => self.picker(cx),
        };
        div()
            .track_focus(&self.focus)
            .key_context("SendToKanban")
            .on_key_down(cx.listener(|_, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.emit(DialogEvent::Close);
                    cx.stop_propagation();
                }
            }))
            .when(!self.done(), |d| d.size_full())
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use socode_core::store::Store;
    use std::sync::{Arc, Mutex};

    fn store() -> Database {
        Arc::new(Mutex::new(
            Store::open(std::path::Path::new(":memory:")).unwrap(),
        ))
    }

    fn card(item: &str) -> SendCard {
        SendCard {
            title: format!("Card {item}"),
            source: TaskSource {
                provider: "monday".into(),
                item_id: item.into(),
                board_id: "9".into(),
                url: format!("https://t.monday.com/boards/9/pulses/{item}"),
            },
        }
    }

    fn kanban(store: &Database, title: &str) -> String {
        let store = locked(store).unwrap();
        let note = store.create_note(Some("/work".into())).unwrap();
        store.set_note_language(&note.id, KANBAN).unwrap();
        let mut upsert = note.upsert(false);
        upsert.title = title.into();
        upsert.body = Board::default().to_json();
        store.upsert_note(&upsert).unwrap().id
    }

    fn board(store: &Database, id: &str) -> Board {
        Board::parse(&locked(store).unwrap().get_note(id).unwrap().unwrap().body)
    }

    #[test]
    fn a_card_goes_to_the_chosen_kanban_and_column_once() {
        let store = store();
        let plan = kanban(&store, "Plan");
        let other = kanban(&store, "Other");
        let sent = send(
            &store,
            &card("1"),
            &Destination::Note(plan.clone()),
            Column::ThisWeek,
            None,
        )
        .unwrap();
        assert_eq!(
            sent,
            Sent::Added {
                note: plan.clone(),
                title: "Plan".into()
            }
        );
        let tasks = board(&store, &plan).tasks;
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].title, "Card 1");
        assert_eq!(tasks[0].column, Column::ThisWeek);
        assert_eq!(tasks[0].source, Some(card("1").source));
        assert!(board(&store, &other).tasks.is_empty());
        // Again: nothing is added, and it says where the card already is.
        let again = send(
            &store,
            &card("1"),
            &Destination::Note(plan.clone()),
            Column::Today,
            None,
        )
        .unwrap();
        assert_eq!(again.text(), "Already on Plan");
        assert_eq!(board(&store, &plan).tasks.len(), 1);
        let listed = targets(&store, &card("1").source).unwrap();
        assert!(listed.iter().any(|t| t.id == plan && t.has_card));
        assert!(listed.iter().any(|t| t.id == other && !t.has_card));
        // A new kanban is a kanban note in the project, holding the card.
        let Sent::Added { note, title } = send(
            &store,
            &card("2"),
            &Destination::New("  ".into()),
            Column::Backlog,
            Some("/work".into()),
        )
        .unwrap() else {
            panic!("a new kanban takes the card");
        };
        assert_eq!(title, "My kanban");
        assert_eq!(
            locked(&store).unwrap().note_languages().unwrap()[&note],
            KANBAN
        );
        assert_eq!(board(&store, &note).tasks[0].column, Column::Backlog);
        assert_eq!(targets(&store, &card("2").source).unwrap().len(), 3);
    }

    fn click(visual: &mut VisualTestContext, selector: &str) {
        let bounds = visual
            .debug_bounds(Box::leak(selector.to_owned().into_boxed_str()))
            .unwrap_or_else(|| panic!("{selector} is on screen"));
        visual.simulate_click(bounds.center(), Default::default());
        visual.run_until_parked();
    }

    #[gpui::test]
    fn the_picker_sends_to_a_clicked_kanban_and_column_then_confirms(cx: &mut TestAppContext) {
        cx.update(|cx| {
            input::bind(cx);
            cx.set_reduce_motion(true);
        });
        let store = store();
        let plan = kanban(&store, "Plan");
        let open = |cx: &mut TestAppContext| {
            let store = store.clone();
            cx.update(|cx| {
                cx.open_window(Default::default(), |_, cx| {
                    cx.new(|cx| SendDialog::new(store, card("1"), None, cx))
                })
                .unwrap()
            })
        };
        let window = open(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        click(visual, "send-kanban-column-today");
        click(visual, &format!("send-kanban-target-{plan}"));
        window
            .update(visual, |dialog, _, _| {
                assert_eq!(
                    dialog.sent().map(Sent::text).as_deref(),
                    Some("Sent to Plan")
                );
            })
            .unwrap();
        assert!(visual.debug_bounds("send-kanban-toast").is_some());
        assert!(visual.debug_bounds("send-kanban-dialog").is_none());
        assert_eq!(board(&store, &plan).tasks[0].column, Column::Today);
        // A second time the row says so, and the card is not added again.
        let window = open(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        window
            .update(visual, |dialog, _, _| assert!(dialog.targets()[0].has_card))
            .unwrap();
        click(visual, &format!("send-kanban-target-{plan}"));
        window
            .update(visual, |dialog, _, _| {
                assert_eq!(
                    dialog.sent().map(Sent::text).as_deref(),
                    Some("Already on Plan")
                );
            })
            .unwrap();
        assert_eq!(board(&store, &plan).tasks.len(), 1);
    }
}
