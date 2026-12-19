//! A monday card's detail (docs/native/sprint-board.md): the item's fields,
//! editable in place (status, priority, assignees, points, due date), its
//! description, subitems, files and updates with a composer, the copy and
//! open actions, and the Start button that hands the card to the shell's
//! Start flow.
//!
//! It is its own entity so every place that shows a monday card shows the
//! same sheet: the Sprint board's drawer and the inspector of a kanban
//! note's monday task. On the board it is *hosted*: the board hands it the
//! card and what it knows of the board ([`Facts`]) and performs the edits
//! itself (`Event::Edit`), so its lanes change at once. On its own it loads
//! everything from the item and board ids (the cache first, then
//! monday.com), writes the edits itself and says so with `Event::Changed`.
use super::{cached_client, caption, card, live_client, menus, model};
use crate::{
    input::{self, Input},
    monday_color::swatch,
    popover::{Anchor, AnchorSlot},
    theme::*,
};
use chrono::NaiveDate;
use gpui::{
    Animation, AnimationExt, AnyElement, App, ClipboardItem, Context, Entity, EventEmitter,
    FocusHandle, Focusable, FontWeight, Role, SharedString, Subscription, Window, div, prelude::*,
    px,
};
use socode_core::integrations::{
    Account, BoardRoles, Cache, Comment, ItemDetail, Provider, Role as ColumnRole, StatusCell,
    StatusKey, TrackerError,
    monday::sprint as monday_sprint,
    sprint::{self, Card, Tag},
    start::{CardLink, CardLinks},
    writeback,
};
use std::{path::PathBuf, rc::Rc, time::Duration};

/// How many updates the sheet asks for.
const UPDATES: usize = 20;
pub(crate) const WIDTH: f32 = 420.;

pub(crate) enum Event {
    /// The close button.
    Close,
    /// Start work on the card, or continue it when a chat already works on
    /// it. The shell opens the Start dialog.
    StartCard { item_id: String, board_id: String },
    /// An edit the host performs (hosted sheets only).
    Edit { item_id: String, edit: Edit },
    /// monday.com took an edit (sheets on their own only), for hosts that
    /// keep a copy of the card.
    #[allow(dead_code)]
    Changed { item_id: String, card: Box<Card> },
    /// A note for the host to show (hosted sheets only; a sheet on its own
    /// shows it inside).
    Notice(String),
    /// Delete the card (hosted sheets only: the host takes it off its board
    /// and writes it); a sheet on its own deletes it and closes.
    Delete { item_id: String },
}

/// A change to the card's fields.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Edit {
    /// A status label; `None` is "No status".
    Status(Option<String>),
    Priority(String),
    /// Adds or takes off a person (a monday user id and name).
    Person {
        id: String,
        name: String,
    },
    Points(Option<f64>),
    Due(Option<NaiveDate>),
}

/// A status the card can take.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StatusChoice {
    /// `None` is "No status".
    pub label: Option<String>,
    pub color: Option<String>,
    pub done: bool,
}

impl StatusChoice {
    fn title(&self) -> &str {
        self.label.as_deref().unwrap_or("No status")
    }
}

/// What the sheet knows besides the item: the board's choices and people,
/// the user and the chats on the card.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Facts {
    /// The sprint the card is in, for the title block.
    pub sprint: Option<String>,
    /// In the order the board shows them.
    pub statuses: Vec<StatusChoice>,
    pub priorities: Vec<Tag>,
    pub people: Vec<model::Person>,
    pub me: Option<Account>,
    pub links: Vec<CardLink>,
    /// The card's columns (writes of a sheet on its own).
    pub roles: BoardRoles,
    /// The priority column is a status column (else a dropdown).
    pub priority_is_status: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    Status,
    Priority,
    Assignees,
}

#[derive(Clone, Default)]
struct Anchors {
    status: AnchorSlot,
    priority: AnchorSlot,
    assignees: AnchorSlot,
}

struct Inputs {
    points: Entity<Input>,
    due: Entity<Input>,
    comment: Entity<Input>,
    title: Entity<Input>,
    description: Entity<Input>,
}

/// What the sheet is editing in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Editing {
    Title,
    Description,
    /// Asking before the card is deleted.
    Delete,
}

pub(crate) struct CardDetail {
    /// The tracker the item lives in.
    provider: Provider,
    editing: Option<Editing>,
    /// A rename, description or delete the tracker is making.
    saving: bool,
    item: String,
    board: String,
    /// The board performs the edits and shows the notes.
    hosted: bool,
    data_dir: Option<PathBuf>,
    project: Option<PathBuf>,
    card: Option<Card>,
    facts: Facts,
    /// The board is being read (sheets on their own).
    reading: bool,
    /// The board could not be read and the item is not known yet.
    card_error: Option<String>,
    /// How the board turns an item into a card, once read.
    schema: Option<socode_core::integrations::BoardSchema>,
    done_label: Option<String>,
    loading: bool,
    data: Option<ItemDetail>,
    error: Option<String>,
    /// The update a reply answers: its id and author.
    reply_to: Option<(String, String)>,
    posting: bool,
    note: Option<String>,
    note_id: u64,
    menu: Option<Menu>,
    anchors: Anchors,
    inputs: Inputs,
    focus: FocusHandle,
    /// The sheet fills its host (the My sprint panel) instead of floating
    /// at its right.
    fill: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Event> for CardDetail {}

impl Focusable for CardDetail {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn field(label: &str, placeholder: &str, cx: &mut App) -> Entity<Input> {
    let (label, placeholder) = (label.to_owned(), placeholder.to_owned());
    cx.new(|cx| {
        let mut input = Input::field(label, placeholder, content(0.38), cx);
        input.set_font_size(12.);
        input
    })
}

impl CardDetail {
    fn new(
        provider: Provider,
        item: String,
        board: String,
        hosted: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let inputs = Inputs {
            points: field("Points", "–", cx),
            due: field("Due date", "YYYY-MM-DD", cx),
            comment: cx.new(|cx| {
                let mut input = Input::inbox_comment(cx);
                input.set_placeholder("Write an update… (⌘↩ to post)", cx);
                input
            }),
            title: field("Title", "Card title", cx),
            description: cx.new(|cx| {
                let mut input = Input::inbox_comment(cx);
                input.set_placeholder("Describe the card… (⌘↩ to save)", cx);
                input
            }),
        };
        let subscriptions = vec![
            cx.subscribe(&inputs.points, |this, input, _: &input::Submitted, cx| {
                let text = input.read(cx).content.to_string();
                this.submit_points(&text, cx);
            }),
            cx.subscribe(&inputs.due, |this, input, _: &input::Submitted, cx| {
                let text = input.read(cx).content.to_string();
                this.submit_due(&text, cx);
            }),
            cx.subscribe(&inputs.comment, |this, _, _: &input::Submitted, cx| {
                this.post_comment(cx)
            }),
            cx.subscribe(&inputs.title, |this, _, _: &input::Submitted, cx| {
                this.save_title(cx)
            }),
            cx.subscribe(&inputs.description, |this, _, _: &input::Submitted, cx| {
                this.save_description(cx)
            }),
        ];
        let mut this = Self {
            provider,
            editing: None,
            saving: false,
            item,
            board,
            hosted,
            data_dir: None,
            project: None,
            card: None,
            facts: Facts::default(),
            reading: false,
            card_error: None,
            schema: None,
            done_label: None,
            loading: false,
            data: None,
            error: None,
            reply_to: None,
            posting: false,
            note: None,
            note_id: 0,
            menu: None,
            anchors: Anchors::default(),
            inputs,
            focus: cx.focus_handle(),
            fill: false,
            _subscriptions: subscriptions,
        };
        this.load_detail(cx);
        this
    }

    /// The board's drawer for `card`: the board keeps the facts current
    /// ([`Self::set_facts`]) and performs the edits.
    pub(crate) fn hosted(card: Card, facts: Facts, cx: &mut Context<Self>) -> Self {
        let mut this = Self::new(
            card.provider,
            card.id.clone(),
            card.board_id.clone(),
            true,
            cx,
        );
        this.set_card(card, cx);
        this.facts = facts;
        this
    }

    /// A sheet on its own for item `item` of board `board` in `provider`:
    /// it reads the board from the cache in `data_dir` (then the tracker)
    /// and the item's details from the tracker. `project` lends its
    /// binding's column roles when it works from the board.
    pub(crate) fn standalone(
        provider: Provider,
        item: String,
        board: String,
        data_dir: Option<PathBuf>,
        project: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self::new(provider, item, board, false, cx);
        this.data_dir = data_dir;
        this.project = project;
        this.load_board(cx);
        this
    }

    /// Fills its host edge to edge, without the floating sheet's frame.
    pub(crate) fn filling(mut self) -> Self {
        self.fill = true;
        self
    }

    #[cfg(test)]
    pub(crate) fn item_id(&self) -> &str {
        &self.item
    }

    #[cfg(test)]
    pub(crate) fn card(&self) -> Option<&Card> {
        self.card.as_ref()
    }

    /// The board's latest copy of the card and what it knows; drawn on the
    /// next frame (the board calls it while drawing).
    pub(crate) fn set_facts(&mut self, card: Card, facts: Facts) {
        self.card = Some(card);
        self.facts = facts;
    }

    /// The card, first seen: its points and due date fill their fields.
    fn set_card(&mut self, card: Card, cx: &mut Context<Self>) {
        let points = card.points.map(model::points_label).unwrap_or_default();
        let due = card
            .due
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        self.inputs
            .points
            .update(cx, |input, cx| input.set_text(points, cx));
        self.inputs
            .due
            .update(cx, |input, cx| input.set_text(due, cx));
        self.card = Some(card);
    }

    /// The item's description, subitems, files and updates.
    fn load_detail(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        let (provider, id) = (self.provider, self.item.clone());
        let project = self.project.clone();
        let work = cx.background_executor().spawn(async move {
            live_client(provider, project.as_deref())?.item_detail(&id, UPDATES)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok(data) => {
                        if this.card.is_none()
                            && let Some(schema) = this.schema.as_ref()
                        {
                            let card = Card::from_item(
                                &data.item,
                                schema,
                                &this.facts.roles,
                                this.done_label.as_deref(),
                            );
                            this.set_card(card, cx);
                        }
                        this.data = Some(data);
                    }
                    Err(error) => this.error = Some(detail_error(this.provider, &error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The board the card is on, for a sheet on its own.
    fn load_board(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.data_dir.clone() else {
            self.card_error = Some(format!(
                "{} data is not available here.",
                self.provider.label()
            ));
            return;
        };
        self.reading = true;
        let (item, board, project) = (self.item.clone(), self.board.clone(), self.project.clone());
        let provider = self.provider;
        let work = cx
            .background_executor()
            .spawn(async move { read_board(provider, &dir, project.as_deref(), &item, &board) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.reading = false;
                match result {
                    Ok(read) => {
                        this.facts = read.facts;
                        this.schema = Some(read.schema);
                        this.done_label = read.done_label;
                        match read.card {
                            Some(card) => this.set_card(card, cx),
                            None => {
                                if let Some(data) = this.data.as_ref() {
                                    let card = Card::from_item(
                                        &data.item,
                                        this.schema.as_ref().unwrap(),
                                        &this.facts.roles,
                                        this.done_label.as_deref(),
                                    );
                                    this.set_card(card, cx);
                                }
                            }
                        }
                    }
                    Err(error) => this.card_error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A note: the host's toast, or a line in the sheet.
    /// Opens the title, the description or the delete question in place.
    fn start_editing(&mut self, editing: Editing, window: &mut Window, cx: &mut Context<Self>) {
        match editing {
            Editing::Title => {
                let title = self
                    .card
                    .as_ref()
                    .map(|c| c.title.clone())
                    .unwrap_or_default();
                self.inputs
                    .title
                    .update(cx, |input, cx| input.set_text(title, cx));
                window.focus(&self.inputs.title.focus_handle(cx), cx);
            }
            Editing::Description => {
                let text = (self.data.as_ref())
                    .map(|d| d.description.clone())
                    .unwrap_or_default();
                self.inputs
                    .description
                    .update(cx, |input, cx| input.set_text(text, cx));
                window.focus(&self.inputs.description.focus_handle(cx), cx);
            }
            Editing::Delete => {}
        }
        self.editing = Some(editing);
        cx.notify();
    }

    pub(crate) fn ask_to_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_editing(Editing::Delete, window, cx);
    }

    pub(crate) fn stop_editing(&mut self, cx: &mut Context<Self>) -> bool {
        let was = self.editing.take().is_some();
        cx.notify();
        was
    }

    /// Runs `op` on the tracker, then `done` with the sheet; a refusal
    /// leaves the field open with a note.
    fn write_in_place(
        &mut self,
        what: &'static str,
        op: impl FnOnce(&dyn sprint::SprintTracker, &str, &str) -> Result<(), TrackerError>
        + Send
        + 'static,
        done: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        self.saving = true;
        let (provider, project) = (self.provider, self.project.clone());
        let (board, item) = (self.board.clone(), self.item.clone());
        let work = cx.background_executor().spawn(async move {
            let client = live_client(provider, project.as_deref())?;
            op(client.as_ref(), &board, &item)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                match result {
                    Ok(()) => {
                        this.editing = None;
                        done(this, cx);
                    }
                    Err(error) => this.notice(format!("{what} failed. {error}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn save_title(&mut self, cx: &mut Context<Self>) {
        let title = self.inputs.title.read(cx).content.trim().to_owned();
        let unchanged = self.card.as_ref().is_some_and(|c| c.title == title);
        if title.is_empty() || unchanged {
            self.stop_editing(cx);
            return;
        }
        let new = title.clone();
        self.write_in_place(
            "Renaming the card",
            move |client, board, item| client.set_title(board, item, &new),
            move |this, cx| {
                if let Some(card) = this.card.as_mut() {
                    card.title = title;
                    cx.emit(Event::Changed {
                        item_id: card.id.clone(),
                        card: Box::new(card.clone()),
                    });
                }
            },
            cx,
        );
    }

    fn save_description(&mut self, cx: &mut Context<Self>) {
        let text = self.inputs.description.read(cx).content.trim().to_owned();
        let new = text.clone();
        self.write_in_place(
            "Changing the description",
            move |client, board, item| client.set_description(board, item, &new),
            move |this, _| {
                if let Some(data) = this.data.as_mut() {
                    data.description = text;
                }
            },
            cx,
        );
    }

    /// Deletes the card: the host does it for a hosted sheet; one on its own
    /// deletes it, then closes.
    fn delete(&mut self, cx: &mut Context<Self>) {
        if self.hosted {
            self.editing = None;
            cx.emit(Event::Delete {
                item_id: self.item.clone(),
            });
            return;
        }
        self.write_in_place(
            "Deleting the card",
            |client, board, item| client.delete_item(board, item),
            |_, cx| cx.emit(Event::Close),
            cx,
        );
    }

    fn notice(&mut self, text: String, cx: &mut Context<Self>) {
        if self.hosted {
            cx.emit(Event::Notice(text));
            return;
        }
        self.note_id += 1;
        let id = self.note_id;
        self.note = Some(text);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(6)).await;
            let _ = this.update(cx, |this, cx| {
                if this.note_id == id {
                    this.note = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let board_id = (self.card.as_ref())
            .map(|c| c.board_id.clone())
            .unwrap_or_else(|| self.board.clone());
        cx.emit(Event::StartCard {
            item_id: self.item.clone(),
            board_id,
        });
    }

    fn submit_points(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.trim().replace(',', ".");
        let points = match text.as_str() {
            "" | "-" | "–" => None,
            text => match text.parse::<f64>() {
                Ok(points) if points >= 0. => Some(points),
                _ => {
                    self.notice("Points must be a number, such as 3 or 0.5.".into(), cx);
                    return;
                }
            },
        };
        if self.card.as_ref().is_some_and(|c| c.points != points) {
            self.edit(Edit::Points(points), cx);
        }
    }

    fn submit_due(&mut self, text: &str, cx: &mut Context<Self>) {
        let due = match text.trim() {
            "" => None,
            text => match NaiveDate::parse_from_str(text, "%Y-%m-%d") {
                Ok(day) => Some(day),
                Err(_) => {
                    self.notice("Write the due date as YYYY-MM-DD.".into(), cx);
                    return;
                }
            },
        };
        if self.card.as_ref().is_some_and(|c| c.due != due) {
            self.edit(Edit::Due(due), cx);
        }
    }

    /// Hands `edit` to the host, or writes it to monday.com after the
    /// sheet shows it; a refusal puts the card back with a note.
    pub(crate) fn edit(&mut self, edit: Edit, cx: &mut Context<Self>) {
        if self.hosted {
            cx.emit(Event::Edit {
                item_id: self.item.clone(),
                edit,
            });
            return;
        }
        let Some(old) = self.card.clone() else {
            return;
        };
        let roles = &self.facts.roles;
        let (what, role, noun) = match &edit {
            Edit::Status(_) => ("Changing the status", ColumnRole::Status, "status"),
            Edit::Priority(_) => ("Changing the priority", ColumnRole::Priority, "priority"),
            Edit::Person { .. } => ("Changing the assignees", ColumnRole::People, "people"),
            Edit::Points(_) => ("Changing the points", ColumnRole::Points, "points"),
            Edit::Due(_) => ("Changing the due date", ColumnRole::Due, "due date"),
        };
        let Some(column) = roles.get(role).map(str::to_owned) else {
            self.notice(format!("This board has no {noun} column."), cx);
            return;
        };
        let mut new = old.clone();
        apply(&mut new, &edit, &column, &self.facts);
        self.card = Some(new.clone());
        let status = self.facts.priority_is_status;
        let written = new.clone();
        let provider = self.provider;
        let project = self.project.clone();
        let work = cx.background_executor().spawn(async move {
            let client = live_client(provider, project.as_deref())?;
            let (board, item) = (&written.board_id, &written.id);
            match edit {
                Edit::Status(Some(label)) => client.set_status(board, item, &column, &label),
                Edit::Status(None) => client.set_value(board, item, &column, ""),
                Edit::Priority(label) if status => client.set_status(board, item, &column, &label),
                Edit::Priority(label) => client.set_value(board, item, &column, &label),
                Edit::Person { .. } => client.set_people(board, item, &column, &written.people_ids),
                Edit::Points(points) => client.set_number(board, item, &column, points),
                Edit::Due(due) => client.set_date(board, item, &column, due),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => cx.emit(Event::Changed {
                        item_id: new.id.clone(),
                        card: Box::new(new),
                    }),
                    Err(error) => {
                        if this.card.as_ref() == Some(&new) {
                            this.card = Some(old);
                        }
                        this.notice(format!("{what} failed. {error}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Posts the composer's text as an update (or a reply), then reads the
    /// updates again.
    fn post_comment(&mut self, cx: &mut Context<Self>) {
        let body = self.inputs.comment.read(cx).content.trim().to_owned();
        if self.posting || body.is_empty() {
            return;
        }
        self.posting = true;
        let item = self.item.clone();
        let parent = self.reply_to.as_ref().map(|(id, _)| id.clone());
        let provider = self.provider;
        let project = self.project.clone();
        let work = cx.background_executor().spawn(async move {
            let client = live_client(provider, project.as_deref())?;
            client.post_update(&item, &body, parent.as_deref())?;
            client.updates(&item, UPDATES)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.posting = false;
                match result {
                    Ok(comments) => {
                        this.reply_to = None;
                        if let Some(data) = this.data.as_mut() {
                            data.comments = comments;
                        }
                        this.inputs
                            .comment
                            .update(cx, |input, cx| input.set_text(String::new(), cx));
                    }
                    Err(error) => this.notice(format!("Posting the update failed. {error}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn open_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        self.menu = (self.menu != Some(menu)).then_some(menu);
        cx.notify();
    }

    /// Closes the open menu; false when none was open.
    pub(crate) fn dismiss_menu(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.menu.take().is_some();
        cx.notify();
        open
    }

    fn entries(&self, menu: Menu) -> Vec<menus::Entry> {
        use menus::{Entry, Item};
        let Some(card) = self.card.as_ref() else {
            return Vec::new();
        };
        match menu {
            Menu::Status => {
                let current = card.status.as_ref().map(|s| s.label.as_str());
                (self.facts.statuses.iter().enumerate())
                    .map(|(ix, choice)| {
                        Entry::Item(Item {
                            dot: Some(swatch(choice.color.as_deref())),
                            checked: choice.label.as_deref() == current,
                            ..Item::new(format!("lane:{ix}"), choice.title())
                        })
                    })
                    .collect()
            }
            Menu::Priority => {
                let current = card.priority.as_ref().map(|p| p.label.as_str());
                (self.facts.priorities.iter())
                    .map(|tag| {
                        Entry::Item(Item {
                            dot: Some(swatch(tag.color.as_deref())),
                            checked: Some(tag.label.as_str()) == current,
                            ..Item::new(format!("priority:{}", tag.label), tag.label.clone())
                        })
                    })
                    .collect()
            }
            Menu::Assignees => {
                let mut entries = Vec::new();
                if let Some(me) = self.facts.me.as_ref() {
                    let assigned = card.people_ids.contains(&me.id);
                    entries.push(Entry::Item(Item {
                        glyph: Some("account-user"),
                        ..Item::new("me", if assigned { "Unassign me" } else { "Assign me" })
                    }));
                    entries.push(Entry::Separator);
                }
                entries.push(Entry::Header("On this board".into()));
                entries.extend(self.facts.people.iter().filter_map(|p| {
                    let id = p.id.clone()?;
                    Some(Entry::Item(Item {
                        avatar: Some(p.name.clone()),
                        checked: card.people_ids.contains(&id),
                        ..Item::new(format!("person:{id}:{}", p.name), p.name.clone())
                    }))
                }));
                entries
            }
        }
    }

    fn pick(&mut self, menu: Menu, id: String, cx: &mut Context<Self>) {
        self.menu = None;
        let edit = match menu {
            Menu::Status => (id.strip_prefix("lane:"))
                .and_then(|ix| ix.parse::<usize>().ok())
                .and_then(|ix| self.facts.statuses.get(ix))
                .map(|choice| Edit::Status(choice.label.clone())),
            Menu::Priority => (id.strip_prefix("priority:")).map(|l| Edit::Priority(l.to_owned())),
            Menu::Assignees if id == "me" => (self.facts.me.clone()).map(|me| Edit::Person {
                id: me.id,
                name: me.name,
            }),
            Menu::Assignees => (id.strip_prefix("person:"))
                .and_then(|rest| rest.split_once(':'))
                .map(|(id, name)| Edit::Person {
                    id: id.to_owned(),
                    name: name.to_owned(),
                }),
        };
        if let Some(edit) = edit {
            self.edit(edit, cx);
        }
        cx.notify();
    }

    fn menu_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.menu?;
        let slot = match menu {
            Menu::Status => &self.anchors.status,
            Menu::Priority => &self.anchors.priority,
            Menu::Assignees => &self.anchors.assignees,
        };
        let pick = cx.weak_entity();
        let dismiss = cx.weak_entity();
        Some(menus::list(
            Anchor::Slot(slot.clone()),
            260.,
            self.entries(menu),
            Rc::new(move |id, _, cx| {
                let _ = pick.update(cx, |this, cx| this.pick(menu, id, cx));
            }),
            move |_, cx| {
                let _ = dismiss.update(cx, |this, cx| {
                    this.menu = None;
                    cx.notify();
                });
            },
        ))
    }
}

/// `card` with `edit` applied, as the sheet shows it before monday.com
/// answers.
fn apply(card: &mut Card, edit: &Edit, column: &str, facts: &Facts) {
    match edit {
        Edit::Status(label) => {
            let choice = facts.statuses.iter().find(|c| &c.label == label);
            card.status = label.as_ref().map(|label| StatusCell {
                column: column.to_owned(),
                label: label.clone(),
                color: choice.and_then(|c| c.color.clone()),
            });
            card.done = choice.is_some_and(|c| c.done);
        }
        Edit::Priority(label) => {
            card.priority = Some(
                (facts.priorities.iter())
                    .find(|t| &t.label == label)
                    .cloned()
                    .unwrap_or(Tag {
                        label: label.clone(),
                        color: None,
                    }),
            )
        }
        Edit::Person { id, name } => card.toggle_person(id, name),
        Edit::Points(points) => card.points = *points,
        Edit::Due(due) => card.due = *due,
    }
}

/// What reading the board found for a sheet on its own.
struct BoardRead {
    card: Option<Card>,
    facts: Facts,
    schema: socode_core::integrations::BoardSchema,
    done_label: Option<String>,
}

/// Reads board `board` (the cache while fresh, else the tracker, else the
/// cache) and makes item `item`'s card and the board's facts.
fn read_board(
    provider: Provider,
    dir: &std::path::Path,
    project: Option<&std::path::Path>,
    item: &str,
    board: &str,
) -> Result<BoardRead, String> {
    let cache = Cache::new(dir, provider);
    let client = live_client(provider, project).unwrap_or_else(|_| cached_client(provider));
    let binding = (project.and_then(writeback::find_config))
        .and_then(|(_, config)| config.into_binding())
        .filter(|(p, b)| *p == provider && !b.board.is_empty() && b.works_from(board))
        .map(|(_, b)| b);
    let snapshot =
        sprint::board_snapshot(client.as_ref(), &cache, board, false).map_err(|e| match e {
            TrackerError::NotConnected => {
                format!("Connect {} to see this card's details.", provider.label())
            }
            other => other.to_string(),
        })?;
    let schema = snapshot.schema;
    let roles = match binding.as_ref() {
        Some(binding) => binding.roles_for(&schema),
        None => BoardRoles::detect(&schema),
    };
    let done_label = (binding.as_ref())
        .and_then(|b| b.label_for(StatusKey::Done))
        .map(str::to_owned);
    let cards: Vec<Card> = (snapshot.items.iter())
        .map(|i| Card::from_item(i, &schema, &roles, done_label.as_deref()))
        .collect();
    let card = cards.iter().find(|c| c.id == item).cloned();
    let mut statuses: Vec<StatusChoice> = (roles.get(ColumnRole::Status))
        .map(|column| schema.status_options(column))
        .unwrap_or_default()
        .iter()
        .map(|o| StatusChoice {
            label: Some(o.label.clone()),
            color: o.color.clone(),
            done: sprint::is_done(
                &o.label,
                roles
                    .get(ColumnRole::Status)
                    .map(|c| schema.status_options(c))
                    .unwrap_or_default(),
                done_label.as_deref(),
            ),
        })
        .collect();
    statuses.push(StatusChoice {
        label: None,
        color: None,
        done: false,
    });
    let priority_column = roles.get(ColumnRole::Priority);
    let from_schema: Vec<Tag> = priority_column
        .map(|column| {
            (schema.status_options(column).iter())
                .map(|o| Tag {
                    label: o.label.clone(),
                    color: o.color.clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    let priorities = if from_schema.is_empty() {
        model::priorities(cards.iter())
    } else {
        from_schema
    };
    let priority_is_status = priority_column
        .and_then(|c| schema.column(c))
        .is_some_and(|c| c.kind == "status");
    // A board per sprint is named for its sprint.
    let sprint = (card.as_ref())
        .and_then(|c| c.sprint_name.clone())
        .or_else(|| {
            monday_sprint::parse_sprint_name(&schema.name, super::today())
                .map(|_| schema.name.clone())
        });
    let facts = Facts {
        sprint,
        statuses,
        priorities,
        people: model::people(cards.iter()),
        me: cache.account(),
        links: CardLinks::load(dir).links(item).to_vec(),
        roles,
        priority_is_status,
    };
    Ok(BoardRead {
        card,
        facts,
        schema,
        done_label,
    })
}

fn detail_error(provider: Provider, error: &TrackerError) -> String {
    match error {
        TrackerError::NotConnected => format!(
            "Connect {} to see the description, subitems and updates.",
            provider.label()
        ),
        other => other.to_string(),
    }
}

impl gpui::Render for CardDetail {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let card = self.card.clone();
        let title = card
            .as_ref()
            .map_or_else(|| format!("#{}", self.item), |c| c.title.clone());
        let body = div()
            .id("sprint-detail-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_5()
            .pt_4()
            .pb_6()
            .flex()
            .flex_col()
            .gap_4()
            .when_some(self.note.clone(), |d, note| d.child(note_line(note, cx)))
            .when(self.editing == Some(Editing::Delete), |d| {
                d.child(delete_question(self, cx))
            })
            .map(|d| match card.as_ref() {
                Some(card) => d
                    .child(title_block(self, card, cx))
                    .child(start_button(self, cx))
                    .child(properties(self, card, cx))
                    .children(sections(self, cx)),
                None => d.child(status_note(
                    self.reading || self.card_error.is_none(),
                    if self.reading || self.card_error.is_none() {
                        "Loading the card…".to_owned()
                    } else {
                        self.card_error.clone().unwrap_or_default()
                    },
                )),
            });
        let sheet = div()
            .id("sprint-detail")
            .debug_selector(|| "sprint-detail".into())
            .track_focus(&self.focus)
            .role(Role::Dialog)
            .aria_label(SharedString::from(title))
            .occlude()
            .map(|d| {
                if self.fill {
                    d.relative().size_full()
                } else {
                    d.absolute()
                        .top(px(8.))
                        .bottom(px(8.))
                        .right(px(8.))
                        .w(px(WIDTH))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(content(0.08))
                        .bg(floating_fill())
                        .shadow(crate::popover::shadow())
                }
            })
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(toolbar(
                self.provider,
                &self.item,
                card.as_ref(),
                self.fill,
                cx,
            ))
            .child(body)
            .children(self.menu_view(cx));
        if cx.reduce_motion() || self.fill {
            sheet.into_any_element()
        } else {
            sheet
                .with_animation(
                    SharedString::from(format!("sprint-detail-{}", self.item)),
                    Animation::new(Duration::from_millis(200))
                        .with_easing(|t| 1. - (1. - t).powi(3)),
                    |el, t| el.opacity(t).right(px(8. - 28. * (1. - t))),
                )
                .into_any_element()
        }
    }
}

fn note_line(note: String, cx: &mut Context<CardDetail>) -> AnyElement {
    div()
        .debug_selector(|| "sprint-detail-note".into())
        .px_3()
        .py_2()
        .rounded(px(10.))
        .bg(content(0.04))
        .flex()
        .items_center()
        .gap_2()
        .text_size(px(12.))
        .child(icon("alert-circle", 14.).text_color(gpui::rgb(0xe2445c)))
        .child(div().flex_1().min_w_0().child(note))
        .child(
            icon_button("sprint-detail-note-close", "Dismiss", "x").on_click(cx.listener(
                |this, _, _, cx| {
                    this.note = None;
                    cx.notify();
                },
            )),
        )
        .into_any_element()
}

/// A filling sheet goes back to its host's list from the left; a floating
/// one closes from the right.
fn toolbar(
    provider: Provider,
    item: &str,
    card: Option<&Card>,
    fill: bool,
    cx: &mut Context<CardDetail>,
) -> AnyElement {
    let id = item.to_owned();
    let shown_id = card.map_or_else(|| format!("#{id}"), Card::display_id);
    let url = card.map(|c| c.url.clone()).unwrap_or_default();
    let copy_id = id.clone();
    let copy_url = url.clone();
    div()
        .h(px(44.))
        .map(|d| if fill { d.pl_2() } else { d.pl_5() })
        .pr_2()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap_1()
        .border_b_1()
        .border_color(content(0.06))
        .when(fill, |d| {
            d.child(
                icon_button("sprint-detail-back", "Back to My sprint", "arrow-left")
                    .size(px(28.))
                    .debug_selector(|| "sprint-detail-back".into())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Close))),
            )
        })
        .child(id_chip(&shown_id, 11.))
        .child(div().flex_1())
        .when(card.is_some(), |d| {
            d.child(
                icon_button("sprint-detail-delete", "Delete card", "trash")
                    .size(px(28.))
                    .debug_selector(|| "sprint-detail-delete".into())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.start_editing(Editing::Delete, window, cx)
                    })),
            )
        })
        .child(
            icon_button("sprint-detail-copy-id", "Copy ID", "copy")
                .size(px(28.))
                .debug_selector(|| "sprint-detail-copy-id".into())
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_id.clone()))
                }),
        )
        .when(!url.is_empty(), |d| {
            d.child(
                icon_button("sprint-detail-copy-link", "Copy link", "git-branch-dot")
                    .size(px(28.))
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy_url.clone()))
                    }),
            )
            .child(
                icon_button(
                    "sprint-detail-open",
                    super::provider_labels(provider).open_card,
                    "external-link",
                )
                .size(px(28.))
                .on_click(move |_, _, cx| cx.open_url(&url)),
            )
        })
        .when(!fill, |d| {
            d.child(
                icon_button("sprint-detail-close", "Close", "x")
                    .size(px(28.))
                    .debug_selector(|| "sprint-detail-close".into())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Close))),
            )
        })
        .into_any_element()
}

/// `#1234567890` in the mono face.
pub(super) fn id_chip(label: &str, size: f32) -> gpui::Div {
    div()
        .flex_shrink_0()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(5.))
        .bg(content(0.05))
        .font_family(crate::fonts::mono())
        .text_size(px(size))
        .text_color(content(0.5))
        .child(label.to_owned())
}

/// "Delete this card?" with its answer.
fn delete_question(view: &CardDetail, cx: &mut Context<CardDetail>) -> AnyElement {
    let gone = match view.provider {
        Provider::GitHub => {
            "It leaves the project; an issue or pull request stays in its repository, a draft is gone."
        }
        Provider::Linear => "Linear keeps it in its trash for a while.",
        _ => "This cannot be undone.",
    };
    div()
        .debug_selector(|| "sprint-detail-delete-question".into())
        .px_3()
        .py_2p5()
        .rounded(px(10.))
        .border_1()
        .border_color(gpui::rgb(0xe2445c))
        .bg(content(0.03))
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(content(0.9))
                .child("Delete this card?"),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(content(0.55))
                .child(gone),
        )
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    super::header::button("sprint-detail-delete-confirm", "Delete")
                        .text_color(gpui::rgb(0xe2445c))
                        .child(if view.saving { "Deleting…" } else { "Delete" })
                        .on_click(cx.listener(|this, _, _, cx| this.delete(cx))),
                )
                .child(
                    super::header::button("sprint-detail-delete-cancel", "Cancel")
                        .child("Cancel")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.stop_editing(cx);
                        })),
                ),
        )
        .into_any_element()
}

fn title_block(view: &CardDetail, card: &Card, cx: &mut Context<CardDetail>) -> AnyElement {
    let sprint = card
        .sprint_name
        .clone()
        .or_else(|| view.facts.sprint.clone());
    let group = card.group.as_ref().map(|g| g.title.clone());
    let status = card
        .status
        .as_ref()
        .map(|s| menus::pill(s.label.clone(), swatch(s.color.as_deref())));
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(if view.editing == Some(Editing::Title) {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(field_frame(&view.inputs.title, 400.))
                .child(caption(if view.saving {
                    "Saving…"
                } else {
                    "↩ to save · Esc to cancel"
                }))
                .into_any_element()
        } else {
            div()
                .id("sprint-detail-title")
                .debug_selector(|| "sprint-detail-title".into())
                .role(Role::Button)
                .aria_label("Rename the card")
                .tooltip(tip("Rename the card"))
                .cursor_text()
                .rounded(px(6.))
                .hover(|s| s.bg(content(0.04)))
                .text_size(px(17.))
                .line_height(px(24.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(content(0.95))
                .child(card.title.clone())
                .on_click(
                    cx.listener(|this, _, window, cx| {
                        this.start_editing(Editing::Title, window, cx)
                    }),
                )
                .into_any_element()
        })
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .text_size(px(11.5))
                .text_color(content(0.5))
                .children(status)
                .when_some(sprint, |d, s| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(icon("kanban", 12.))
                            .child(s),
                    )
                })
                .when_some(group, |d, g| {
                    d.child(div().text_color(content(0.3)).child("/"))
                        .child(div().truncate().child(g))
                }),
        )
        .into_any_element()
}

fn start_button(view: &CardDetail, cx: &mut Context<CardDetail>) -> AnyElement {
    let linked = &view.facts.links;
    let label = if linked.is_empty() {
        "Start"
    } else {
        "Continue"
    };
    let hint = match linked.last().and_then(|l| l.branch.clone()) {
        Some(branch) => format!("Working on {branch}"),
        None if linked.is_empty() => "Open a chat on this card, with a branch or worktree".into(),
        None => "A chat already works on this card".into(),
    };
    let (fill, ink) = primary_action(true).unwrap_or_else(|| (accent_color(), white(1.)));
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .id("sprint-detail-start")
                .debug_selector(|| "sprint-detail-start".into())
                .role(Role::Button)
                .aria_label(label)
                .h(px(36.))
                .rounded(px(8.))
                .bg(fill)
                .text_color(ink)
                .flex()
                .items_center()
                .justify_center()
                .gap_2()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .shadow(vec![
                    gpui::BoxShadow::new(px(0.), px(2.), fill.opacity(0.22))
                        .blur_radius(px(8.))
                        .spread_radius(px(-2.)),
                ])
                .hover(move |s| s.bg(fill.opacity(0.9)))
                .child(icon("play", 13.).text_color(ink))
                .child(label)
                .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(content(0.45))
                .text_center()
                .child(hint),
        )
        .into_any_element()
}

/// The inspector's label column.
const LABEL_WIDTH: f32 = 96.;

/// One labelled line of the properties: a label column, then the value.
fn property(label: &'static str, value: impl IntoElement) -> gpui::Div {
    div()
        .min_h(px(34.))
        .py(px(3.))
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(px(LABEL_WIDTH))
                .flex_shrink_0()
                .text_size(px(12.))
                .text_color(content(0.5))
                .child(label),
        )
        .child(div().flex_1().min_w_0().flex().items_center().child(value))
}

/// A tinted label that opens a menu.
fn picker(
    name: &'static str,
    text: String,
    color: Option<&str>,
    slot: &AnchorSlot,
) -> gpui::Stateful<gpui::Div> {
    let tint = swatch(color);
    div()
        .id(name)
        .debug_selector(move || name.into())
        .role(Role::Button)
        .aria_label(SharedString::from(text.clone()))
        .relative()
        .max_w_full()
        .h(px(28.))
        .px_2()
        .rounded(px(8.))
        .bg(tint.opacity(0.14))
        .flex()
        .items_center()
        .gap_1p5()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(content(0.9))
        .cursor_pointer()
        .hover(move |s| s.bg(tint.opacity(0.24)))
        .child(slot.probe())
        .child(div().size(px(8.)).flex_shrink_0().rounded_full().bg(tint))
        .child(div().min_w_0().truncate().child(text))
        .child(icon("chevron-down", 11.).text_color(content(0.5)))
}

fn field_frame(input: &Entity<Input>, width: f32) -> gpui::Div {
    div()
        .w(px(width))
        .h(px(28.))
        .px_2()
        .rounded(px(8.))
        .bg(content(0.045))
        .flex()
        .items_center()
        .child(input.clone())
}

fn properties(view: &CardDetail, card: &Card, cx: &mut Context<CardDetail>) -> AnyElement {
    let status = card.status.as_ref();
    let status_text = status.map_or("No status".to_owned(), |s| s.label.clone());
    let priority = card.priority.as_ref();
    let today = super::today();
    let assignees = div()
        .id("sprint-detail-assignees")
        .debug_selector(|| "sprint-detail-assignees".into())
        .role(Role::Button)
        .aria_label("Assignees")
        .relative()
        .min_h(px(28.))
        .ml(px(-6.))
        .px_1p5()
        .py_0p5()
        .rounded(px(8.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .hover(|s| s.bg(content(0.06)))
        .child(view.anchors.assignees.probe())
        .children(card.people.iter().map(|name| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_size(px(12.))
                .child(menus::avatar(name, 20.))
                .child(name.clone())
        }))
        .when(card.people.is_empty(), |d| {
            d.child(
                div()
                    .text_size(px(12.))
                    .text_color(content(0.4))
                    .child("Unassigned"),
            )
        })
        .child(icon("plus", 12.).text_color(content(0.45)))
        .on_click(cx.listener(|this, _, _, cx| this.open_menu(Menu::Assignees, cx)));
    let overdue = card.overdue(today);
    let tags: Vec<String> = card.kind.iter().chain(&card.epic).cloned().collect();
    let rows = div()
        .flex()
        .flex_col()
        .child(property(
            "Status",
            picker(
                "sprint-detail-status",
                status_text,
                status.and_then(|s| s.color.as_deref()),
                &view.anchors.status,
            )
            .on_click(cx.listener(|this, _, _, cx| this.open_menu(Menu::Status, cx))),
        ))
        .when(view.facts.roles.priority.is_some(), |d| {
            d.child(property(
                "Priority",
                picker(
                    "sprint-detail-priority",
                    priority.map_or("Set priority".to_owned(), |p| p.label.clone()),
                    priority.and_then(|p| p.color.as_deref()),
                    &view.anchors.priority,
                )
                .on_click(cx.listener(|this, _, _, cx| this.open_menu(Menu::Priority, cx))),
            ))
        })
        .when(view.facts.roles.people.is_some(), |d| {
            d.child(property("Assignees", assignees))
        })
        .when(view.facts.roles.points.is_some(), |d| {
            d.child(property(
                "Points",
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(field_frame(&view.inputs.points, 72.))
                    .child(caption("↩ to save")),
            ))
        })
        .when(view.facts.roles.due.is_some(), |d| {
            d.child(property(
                "Due",
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(field_frame(&view.inputs.due, 120.))
                    .when(overdue, |d| {
                        d.child(menus::pill("Overdue", gpui::rgb(0xe2445c).into()))
                    }),
            ))
        })
        .when(!tags.is_empty(), |d| {
            d.child(property(
                "Type",
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .children(tags.into_iter().map(card::tag)),
            ))
        });
    section("Details", None, rows)
}

/// A titled part of the inspector, under a hairline.
fn section(title: &'static str, count: Option<usize>, body: impl IntoElement) -> AnyElement {
    div()
        .pt_4()
        .border_t_1()
        .border_color(content(0.07))
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .h(px(20.))
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(content(0.8))
                .child(title)
                .when_some(count, |d, n| {
                    d.child(
                        div()
                            .text_color(content(0.4))
                            .font_weight(FontWeight::NORMAL)
                            .child(n.to_string()),
                    )
                }),
        )
        .child(body)
        .into_any_element()
}

fn muted(text: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(12.))
        .text_color(content(0.45))
        .child(text.into())
}

/// A line saying what is loading, or why it could not.
fn status_note(loading: bool, text: String) -> AnyElement {
    div()
        .debug_selector(|| "sprint-detail-status-note".into())
        .px_3()
        .py_2p5()
        .rounded(px(10.))
        .bg(content(0.03))
        .flex()
        .items_center()
        .gap_2()
        .when(loading, |d| d.child(icon("loader", 13.)))
        .child(muted(text))
        .into_any_element()
}

fn sections(view: &CardDetail, cx: &mut Context<CardDetail>) -> Vec<AnyElement> {
    let Some(data) = view.data.as_ref() else {
        let text = if view.loading {
            "Loading the description and updates…".to_owned()
        } else {
            view.error.clone().unwrap_or_default()
        };
        return vec![status_note(view.loading, text)];
    };
    let mut out = Vec::new();
    let description = data.description.trim().to_owned();
    let editing = view.editing == Some(Editing::Description);
    out.push(section(
        "Description",
        None,
        if editing {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .min_h(px(90.))
                        .px_3()
                        .py_2()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(accent_color().opacity(0.5))
                        .bg(content(0.03))
                        .child(view.inputs.description.clone()),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            super::header::button("sprint-detail-description-save", "Save")
                                .child(if view.saving { "Saving…" } else { "Save" })
                                .on_click(cx.listener(|this, _, _, cx| this.save_description(cx))),
                        )
                        .child(
                            super::header::button("sprint-detail-description-cancel", "Cancel")
                                .child("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.stop_editing(cx);
                                })),
                        ),
                )
                .into_any_element()
        } else {
            div()
                .id("sprint-detail-description")
                .debug_selector(|| "sprint-detail-description".into())
                .role(Role::Button)
                .aria_label("Edit the description")
                .tooltip(tip("Edit the description"))
                .cursor_text()
                .rounded(px(6.))
                .hover(|s| s.bg(content(0.04)))
                .child(if description.is_empty() {
                    muted("No description — click to write one").into_any_element()
                } else {
                    div()
                        .text_size(px(12.5))
                        .line_height(px(19.))
                        .text_color(content(0.82))
                        .child(description)
                        .into_any_element()
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.start_editing(Editing::Description, window, cx)
                }))
                .into_any_element()
        },
    ));
    if !data.subitems.is_empty() {
        out.push(section(
            "Subitems",
            Some(data.subitems.len()),
            div()
                .flex()
                .flex_col()
                .gap_1()
                .children(data.subitems.iter().map(|sub| {
                    div()
                        .px_2p5()
                        .py(px(6.))
                        .rounded(px(8.))
                        .bg(content(0.03))
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(12.))
                        .child(icon("circle-dashed", 12.))
                        .child(div().flex_1().min_w_0().truncate().child(sub.title.clone()))
                        .when_some(sub.status.clone().filter(|s| !s.is_empty()), |d, s| {
                            d.child(menus::pill(s, content(0.6)))
                        })
                })),
        ));
    }
    if !data.files.is_empty() {
        out.push(section(
            "Files",
            Some(data.files.len()),
            div()
                .flex()
                .flex_col()
                .gap_1()
                .children(data.files.iter().enumerate().map(|(ix, file)| {
                    let url = file.url.clone();
                    div()
                        .id(("sprint-detail-file", ix))
                        .px_2p5()
                        .py(px(6.))
                        .rounded(px(8.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(12.))
                        .when(!url.is_empty(), |d| {
                            d.cursor_pointer()
                                .hover(|s| s.bg(content(0.06)))
                                .on_click(move |_, _, cx| cx.open_url(&url))
                        })
                        .child(icon("file", 13.))
                        .child(div().flex_1().min_w_0().truncate().child(file.name.clone()))
                })),
        ));
    }
    out.push(section(
        "Updates",
        Some(data.comments.len()),
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(composer(view, cx))
            .children(
                data.comments
                    .iter()
                    .enumerate()
                    .map(|(ix, comment)| thread(ix, comment, cx)),
            ),
    ));
    out
}

fn composer(view: &CardDetail, cx: &mut Context<CardDetail>) -> AnyElement {
    let posting = view.posting;
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .p_2()
        .rounded(px(12.))
        .border_1()
        .border_color(content(0.09))
        .bg(content(0.025))
        .when_some(view.reply_to.clone(), |d, (_, author)| {
            d.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(11.))
                    .text_color(content(0.5))
                    .child(format!("Replying to {author}"))
                    .child(
                        icon_button("sprint-reply-cancel", "Cancel reply", "x").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.reply_to = None;
                                cx.notify();
                            }),
                        ),
                    ),
            )
        })
        .child(div().px_1().child(view.inputs.comment.clone()))
        .child(
            div().flex().justify_end().child(
                div()
                    .id("sprint-post-update")
                    .debug_selector(|| "sprint-post-update".into())
                    .role(Role::Button)
                    .aria_label("Post update")
                    .h(px(26.))
                    .px_3()
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .bg(content(if posting { 0.05 } else { 0.9 }))
                    .text_color(if posting {
                        content(0.4)
                    } else {
                        let mut ink = shell_fill();
                        ink.a = 1.;
                        ink
                    })
                    .cursor_pointer()
                    .child(if posting { "Posting…" } else { "Post" })
                    .on_click(cx.listener(|this, _, _, cx| this.post_comment(cx))),
            ),
        )
        .into_any_element()
}

fn when_label(at: Option<&str>) -> String {
    let Some(at) = at else {
        return String::new();
    };
    chrono::DateTime::parse_from_rfc3339(at)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%b %-d, %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| at.get(..10).unwrap_or(at).to_owned())
}

fn comment_view(comment: &Comment, size: f32) -> gpui::Div {
    div()
        .flex()
        .items_start()
        .gap_2()
        .child(menus::avatar(&comment.author, size))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_size(px(12.))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(comment.author.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(content(0.4))
                                .child(when_label(comment.created_at.as_deref())),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .text_color(content(0.85))
                        .child(comment.body.trim().to_owned()),
                ),
        )
}

fn thread(ix: usize, comment: &Comment, cx: &mut Context<CardDetail>) -> AnyElement {
    let reply = (!comment.id.is_empty()).then(|| (comment.id.clone(), comment.author.clone()));
    div()
        .flex()
        .flex_col()
        .gap_2()
        .pb_3()
        .border_b_1()
        .border_color(content(0.06))
        .child(comment_view(comment, 24.))
        .children(comment.replies.iter().map(|r| {
            div()
                .ml(px(32.))
                .pl_3()
                .border_l_2()
                .border_color(content(0.08))
                .child(comment_view(r, 20.))
        }))
        .when_some(reply, |d, reply| {
            d.child(
                div()
                    .id(("sprint-reply", ix))
                    .ml(px(32.))
                    .text_size(px(11.5))
                    .text_color(content(0.5))
                    .cursor_pointer()
                    .hover(|s| s.text_color(accent_color()))
                    .child("Reply")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.reply_to = Some(reply.clone());
                        window.focus(&this.inputs.comment.focus_handle(cx), cx);
                        cx.notify();
                    })),
            )
        })
        .into_any_element()
}
