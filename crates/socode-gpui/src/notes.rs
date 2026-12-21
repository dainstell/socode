//! The desktop Notes split view, backed by the same notes and image assets.
mod kanban;
mod preview;

use crate::{
    explorer::DraggedFile,
    input::{self, Input},
    popover::{Anchor, AnchorSlot, popover},
    runtime::{Database, locked},
    theme::*,
};
use gpui::{
    AnyElement, App, ClipboardItem, Context, CursorStyle, Entity, EventEmitter, ExternalPaths,
    FocusHandle, Focusable, FontWeight, MouseButton, Role, SharedString, Subscription, Task,
    Window, div, prelude::*, px,
};
use socode_core::{
    kanban::{Board, KANBAN},
    monday_note::{MONDAY, MondayNote},
    notes::{self, Note, NoteLanguage},
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

/// What the language list is choosing for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Picker {
    /// The type of a note about to be created.
    New,
    /// A new type for the open note.
    Change,
}

pub(crate) enum Event {
    Close,
    OpenSource(i64),
    AddToChat(Note),
    /// An old monday.com note opens Sprint mode, on its board when it has
    /// one (docs/native/sprint-board.md).
    OpenSprintBoard(MondayNote),
    /// "Start" in a kanban task's monday inspector: the Start flow.
    StartCard {
        item_id: String,
        board_id: String,
    },
}

pub(crate) struct Notes {
    store: Database,
    notes: Vec<Note>,
    selected: Option<String>,
    query: Entity<Input>,
    title: Entity<Input>,
    body: Entity<Input>,
    tag: Entity<Input>,
    project_query: Entity<Input>,
    language_query: Entity<Input>,
    new_anchor: AnchorSlot,
    change_anchor: AnchorSlot,
    picker: Option<Picker>,
    languages: HashMap<String, String>,
    syntax: Arc<Mutex<Option<crate::editor_syntax::Session>>>,
    analysis: Option<Task<()>>,
    project_anchor: AnchorSlot,
    project_open: bool,
    cwd: String,
    /// With project tabs, the project whose notes the list shows; notes
    /// saved outside any project show in every project.
    scope: Option<String>,
    /// Shows every project's notes despite `scope`.
    all_projects: bool,
    projects: Vec<String>,
    appearances: HashMap<String, socode_core::project_appearance::ProjectAppearance>,
    source: bool,
    modes: HashMap<String, bool>,
    document: Option<Entity<preview::Preview>>,
    /// The open note's board, when it is a kanban note.
    kanban: Entity<kanban::KanbanBoard>,
    dirty: bool,
    revision: u64,
    loading: bool,
    error: Option<String>,
    debounce: Option<Task<()>>,
    image_busy: bool,
    image_drag: bool,
    list_width: f32,
    resize: Option<(f32, f32)>,
    hovered: Option<String>,
    renaming: Option<String>,
    rename: Entity<Input>,
    confirm_delete: Option<String>,
    blurs_bound: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Event> for Notes {}
impl Focusable for Notes {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query.focus_handle(cx)
    }
}

impl Notes {
    pub(crate) fn new(store: Database, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| Input::field("Filter notes", "Filter notes", content(0.4), cx));
        query.update(cx, |input, _| input.set_font_size(12.));
        let title = cx.new(|cx| {
            let mut input = Input::field("Note title", "Untitled", content(0.35), cx);
            input.set_font_size(20.);
            input.set_max_chars(notes::MAX_TITLE);
            input
        });
        let body = cx.new(|cx| {
            let mut input = Input::editor(cx);
            input.set_font_size(13.);
            input.set_editor_path("note.md".into());
            input.set_max_chars(notes::MAX_BODY);
            input
        });
        let tag = cx.new(|cx| {
            let mut input = Input::field("Add note tag", "Add tag…", content(0.35), cx);
            input.set_font_size(11.);
            input.set_max_chars(notes::MAX_TAG_LENGTH + 1);
            input
        });
        let project_query =
            cx.new(|cx| Input::field("Find project", "Find project…", content(0.4), cx));
        let language_query =
            cx.new(|cx| Input::field("Filter languages", "Filter languages…", content(0.4), cx));
        let rename = cx.new(|cx| {
            let mut input = Input::field("Rename note", "Untitled", content(0.35), cx);
            input.set_font_size(13.);
            input.set_max_chars(notes::MAX_TITLE);
            input
        });
        let board = cx.new(kanban::KanbanBoard::new);
        let data_dir = (locked(&store).ok())
            .and_then(|store| store.data_dir().map(std::path::Path::to_path_buf));
        board.update(cx, |board, _| board.set_context(data_dir, None));
        let subscriptions = vec![
            cx.subscribe(&query, |_, _, _: &input::Changed, cx| cx.notify()),
            cx.subscribe(&title, |this, _, _: &input::Changed, cx| this.edited(cx)),
            cx.subscribe(&body, |this, _, _: &input::Changed, cx| {
                this.highlight_source(cx);
                this.edited(cx);
            }),
            cx.subscribe(&body, |this, _, event: &input::Rejected, cx| {
                this.error = Some(event.0.into());
                cx.notify();
            }),
            cx.subscribe(&tag, |this, _, _: &input::Changed, cx| {
                if this.tag.read(cx).content.ends_with(',') {
                    this.add_tag(cx);
                }
            }),
            cx.subscribe(&tag, |this, _, _: &input::Submitted, cx| this.add_tag(cx)),
            cx.subscribe(&title, |this, _, _: &input::Submitted, cx| this.flush(cx)),
            cx.subscribe(&rename, |this, _, _: &input::Submitted, cx| {
                this.commit_rename(cx)
            }),
            cx.subscribe(&project_query, |_, _, _: &input::Changed, cx| cx.notify()),
            cx.subscribe(&language_query, |_, _, _: &input::Changed, cx| cx.notify()),
            // A board edit becomes the note's body, saved like any typing.
            cx.subscribe(&board, |this, board, _: &kanban::Changed, cx| {
                let json = board.read(cx).board().to_json();
                this.body.update(cx, |input, cx| input.set_text(json, cx));
            }),
            cx.subscribe(&board, |_, _, event: &kanban::StartCard, cx| {
                cx.emit(Event::StartCard {
                    item_id: event.item_id.clone(),
                    board_id: event.board_id.clone(),
                })
            }),
        ];
        let mut this = Self {
            store,
            notes: Vec::new(),
            selected: None,
            query,
            title,
            body,
            tag,
            project_query,
            language_query,
            new_anchor: AnchorSlot::default(),
            change_anchor: AnchorSlot::default(),
            picker: None,
            languages: HashMap::new(),
            syntax: Default::default(),
            analysis: None,
            project_anchor: AnchorSlot::default(),
            project_open: false,
            cwd: String::new(),
            scope: None,
            all_projects: false,
            projects: Vec::new(),
            appearances: HashMap::new(),
            source: false,
            modes: HashMap::new(),
            document: None,
            kanban: board,
            dirty: false,
            revision: 0,
            loading: true,
            error: None,
            debounce: None,
            image_busy: false,
            image_drag: false,
            list_width: 280.,
            resize: None,
            hovered: None,
            renaming: None,
            rename,
            confirm_delete: None,
            blurs_bound: false,
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        this
    }

    pub(crate) fn set_appearances(
        &mut self,
        appearances: HashMap<String, socode_core::project_appearance::ProjectAppearance>,
        cx: &mut Context<Self>,
    ) {
        self.appearances = appearances;
        cx.notify();
    }

    fn project_mark(&self, path: &str, side: f32) -> AnyElement {
        crate::project_settings::project_icon(
            &self.appearances.get(path).cloned().unwrap_or_default(),
            &project_name(path),
            side,
        )
    }

    /// The language of the open note, Markdown when none is open.
    fn current_language(&self) -> &'static NoteLanguage {
        self.selected
            .as_ref()
            .and_then(|id| self.languages.get(id))
            .map_or_else(
                || notes::language(notes::DEFAULT_LANGUAGE),
                |id| notes::language(id),
            )
    }

    fn is_kanban(&self, id: &str) -> bool {
        self.languages
            .get(id)
            .is_some_and(|language| language == KANBAN)
    }

    fn selected_is_kanban(&self) -> bool {
        self.selected
            .as_deref()
            .is_some_and(|id| self.is_kanban(id))
    }

    fn is_monday(&self, id: &str) -> bool {
        self.languages
            .get(id)
            .is_some_and(|language| language == MONDAY)
    }

    fn selected_is_monday(&self) -> bool {
        self.selected
            .as_deref()
            .is_some_and(|id| self.is_monday(id))
    }

    fn language_of(&self, id: &str) -> &'static NoteLanguage {
        notes::language(self.languages.get(id).map_or("", String::as_str))
    }

    /// Colours the editor for the note's language: Markdown headings here, any
    /// other type through the same analysis the file editor uses.
    fn highlight_source(&mut self, cx: &mut Context<Self>) {
        if self.selected_is_kanban() || self.selected_is_monday() {
            // A board's body is its JSON, never shown as text.
            self.analysis = None;
            return;
        }
        let language = self.current_language();
        let path = format!("note.{}", language.extension);
        self.body
            .update(cx, |input, _| input.set_editor_path(path.clone()));
        if language.id != notes::DEFAULT_LANGUAGE {
            self.schedule_analysis(path, cx);
            return;
        }
        self.analysis = None;
        let text = self.body.read(cx).content.clone();
        let mut at = 0;
        let mut analysis = crate::editor_analysis::Analysis::default();
        for line in text.split_inclusive('\n') {
            let start = at;
            at += line.len();
            let trimmed = line.trim_start_matches(' ');
            let count = trimmed.bytes().take_while(|byte| *byte == b'#').count();
            if line.len() - trimmed.len() <= 3
                && (1..=6).contains(&count)
                && trimmed[count..].starts_with(char::is_whitespace)
            {
                analysis.tokens.push(crate::editor_analysis::Token {
                    from: start,
                    to: at - usize::from(line.ends_with('\n')),
                    kind: "var(--color-markdown-heading)".into(),
                });
            }
        }
        self.body
            .update(cx, |input, cx| input.set_editor_analysis(analysis, cx));
    }

    fn schedule_analysis(&mut self, path: String, cx: &mut Context<Self>) {
        let text = self.body.read(cx).content.clone();
        let syntax = crate::editor_syntax::supports(&path).then(|| self.syntax.clone());
        self.analysis = Some(cx.spawn(async move |this, cx| {
            if syntax.is_none() {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
            }
            let source = text.clone();
            let work = cx.background_executor().spawn(async move {
                match syntax {
                    Some(syntax) => crate::editor_syntax::analyze(&syntax, &path, &source, None),
                    None => crate::editor_analysis::analyze(&path, &source, None),
                }
            });
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.body.read(cx).content == text
                    && let Ok(analysis) = result
                {
                    this.body
                        .update(cx, |input, cx| input.set_editor_analysis(analysis, cx));
                }
            });
        }));
    }

    pub(crate) fn set_context(
        &mut self,
        cwd: String,
        projects: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let project = (!cwd.is_empty()).then(|| PathBuf::from(&cwd));
        self.kanban
            .update(cx, |board, _| board.set_context(None, project));
        self.cwd = cwd;
        self.projects = projects;
        cx.notify();
    }

    /// Narrows the list to one project's notes, or (`None`) shows them all.
    pub(crate) fn set_scope(&mut self, scope: Option<String>, cx: &mut Context<Self>) {
        if self.scope == scope {
            return;
        }
        self.scope = scope;
        self.all_projects = false;
        self.reselect_shown(cx);
    }

    fn shown(&self, note: &Note) -> bool {
        self.all_projects || note.in_project(self.scope.as_deref())
    }

    fn first_shown(&self) -> Option<String> {
        let note = self.notes.iter().find(|note| self.shown(note))?;
        Some(note.id.clone())
    }

    /// Moves the selection to the first listed note when it left the list.
    fn reselect_shown(&mut self, cx: &mut Context<Self>) {
        self.flush(cx);
        let listed = (self.selected.as_ref())
            .is_some_and(|id| self.notes.iter().any(|n| &n.id == id && self.shown(n)));
        if !self.dirty && !listed {
            self.load_selection(self.first_shown(), cx);
        }
        cx.notify();
    }

    /// How many notes the list holds, once it has loaded.
    pub(crate) fn count(&self) -> Option<usize> {
        (!self.loading).then_some(self.notes.len())
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.flush(cx);
        if self.dirty {
            return;
        }
        let revision = self.revision;
        let store = self.store.clone();
        let work = cx.background_executor().spawn(async move {
            let store = locked(&store)?;
            Ok::<_, String>((store.list_notes()?, store.note_languages()?))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                if this.revision != revision {
                    return;
                }
                match result {
                    Ok((mut notes, languages)) => {
                        this.languages = languages;
                        // Preserve edits made while the refresh was in flight.
                        if this.dirty
                            && let Some(draft) = this.draft(cx)
                        {
                            notes.retain(|note| note.id != draft.id);
                            notes.insert(0, draft);
                        }
                        this.notes = notes;
                        if let Some(id) = &this.confirm_delete
                            && !this.notes.iter().any(|note| &note.id == id)
                        {
                            this.confirm_delete = None;
                        }
                        if let Some(id) = &this.renaming
                            && !this.notes.iter().any(|note| &note.id == id)
                        {
                            this.renaming = None;
                        }
                        if let Some(id) = &this.hovered
                            && !this.notes.iter().any(|note| &note.id == id)
                        {
                            this.hovered = None;
                        }
                        let next = this
                            .selected
                            .clone()
                            .filter(|id| {
                                this.notes
                                    .iter()
                                    .any(|note| &note.id == id && this.shown(note))
                            })
                            .or_else(|| this.first_shown());
                        if !this.dirty || next != this.selected || this.document.is_none() {
                            this.load_selection(next, cx);
                        }
                        this.error = None;
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads the note `id` again from the store, after something else
    /// wrote it (a Sprint card sent to a kanban note). The open note shows
    /// the new body unless it has edits of its own.
    pub(crate) fn reload_note(&mut self, id: &str, cx: &mut Context<Self>) -> Option<Note> {
        let fresh = locked(&self.store)
            .and_then(|store| Ok((store.get_note(id)?, store.note_languages()?)));
        let note = match fresh {
            Ok((note, languages)) => {
                self.languages = languages;
                note?
            }
            Err(error) => {
                self.error = Some(error);
                return None;
            }
        };
        // A list read still on its way holds the old body.
        self.revision = self.revision.wrapping_add(1);
        self.loading = false;
        self.notes.retain(|saved| saved.id != note.id);
        self.notes.push(note.clone());
        self.notes
            .sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(a.id.cmp(&b.id)));
        if self.selected.as_deref() == Some(id) && !self.dirty {
            self.load_selection(Some(id.to_owned()), cx);
        }
        cx.notify();
        Some(note)
    }

    /// Shows the note `id`, even outside the project's scope.
    pub(crate) fn open_note(&mut self, id: String, cx: &mut Context<Self>) {
        self.flush(cx);
        let Some(note) = self.reload_note(&id, cx) else {
            return;
        };
        if !self.shown(&note) {
            self.all_projects = true;
        }
        if self.selected.as_deref() != Some(id.as_str()) {
            self.load_selection(Some(id), cx);
        }
    }

    #[cfg(test)]
    pub(crate) fn selected_note(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    #[cfg(test)]
    fn draft_title(&self) -> String {
        (self.notes.iter())
            .find(|note| Some(&note.id) == self.selected.as_ref())
            .map(|note| note.title.clone())
            .unwrap_or_default()
    }

    fn draft(&self, cx: &App) -> Option<Note> {
        let mut note = self
            .notes
            .iter()
            .find(|note| Some(&note.id) == self.selected.as_ref())?
            .clone();
        note.title = self.title.read(cx).content.to_string();
        note.body = self.body.read(cx).content.to_string();
        Some(note)
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        // With no note open there is nothing to save. Clearing the editors
        // fires this too, and a dirty flag nothing can clear blocks "New note".
        if self.selected.is_none() {
            return;
        }
        self.dirty = true;
        self.revision = self.revision.wrapping_add(1);
        self.error = None;
        self.debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            let _ = this.update(cx, |this, cx| this.persist(false, cx));
        }));
        cx.notify();
    }

    /// Serializing at the editor boundary means a delayed save never overwrites
    /// a newer edit or resurrects a deleted note.
    pub(crate) fn flush(&mut self, cx: &mut Context<Self>) {
        self.add_tag(cx);
        self.persist(true, cx);
    }

    fn persist(&mut self, finalize: bool, cx: &mut Context<Self>) {
        self.debounce = None;
        let Some(mut draft) = self.draft(cx) else {
            self.dirty = false;
            return;
        };
        let saved_title = self
            .notes
            .iter()
            .find(|note| note.id == draft.id)
            .map(|note| note.title.clone())
            .unwrap_or_default();
        if !self.dirty && !(finalize && (draft.slug_pending || draft.title != saved_title)) {
            return;
        }
        self.dirty = true;
        if draft.title.trim().is_empty() {
            draft.title = if finalize {
                if self.is_kanban(&draft.id) {
                    "Untitled board".into()
                } else {
                    notes::title(&draft.body)
                }
            } else {
                saved_title
            };
        }
        let result =
            locked(&self.store).and_then(|store| store.upsert_note(&draft.upsert(finalize)));
        match result {
            Ok(saved) => {
                self.revision = self.revision.wrapping_add(1);
                if finalize {
                    self.title
                        .update(cx, |input, cx| input.set_text(saved.title.clone(), cx));
                }
                self.notes.retain(|note| note.id != saved.id);
                self.notes.push(saved);
                self.notes
                    .sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(a.id.cmp(&b.id)));
                self.dirty = false;
                self.error = None;
            }
            Err(error) => self.error = Some(format!("Could not save note: {error}")),
        }
        cx.notify();
    }

    fn select(&mut self, id: String, cx: &mut Context<Self>) {
        if self.confirm_delete.as_ref() == Some(&id) || self.renaming.as_ref() == Some(&id) {
            return;
        }
        self.commit_rename(cx);
        let cleared = self.confirm_delete.take().is_some();
        if self.selected.as_ref() != Some(&id) {
            self.flush(cx);
            if self.dirty {
                if cleared {
                    cx.notify();
                }
                return;
            }
            self.load_selection(Some(id), cx);
        } else if cleared {
            cx.notify();
        }
        self.open_sprint_board(cx);
    }

    /// An old monday.com note opens Sprint mode, on its board when it has
    /// one. Such notes are kept, but no longer drawn here.
    fn open_sprint_board(&mut self, cx: &mut Context<Self>) {
        if self.selected_is_monday() {
            let note = MondayNote::parse(&self.body.read(cx).content);
            cx.emit(Event::OpenSprintBoard(note));
        }
    }

    /// What an old monday.com note shows: one line, linking to Sprint mode.
    fn sprint_handoff(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("monday-note-handoff")
            .debug_selector(|| "monday-note-handoff".into())
            .role(Role::Link)
            .aria_label("Open Sprint mode")
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(px(13.))
            .text_color(content(0.6))
            .cursor_pointer()
            .hover(|s| s.text_color(content(1.)))
            .child(icon("kanban", 13.))
            .child("This board now lives on the Sprint board.")
            .child(div().underline().child("Open Sprint mode"))
            .on_click(cx.listener(|this, _, _, cx| this.open_sprint_board(cx)))
            .into_any_element()
    }

    fn load_selection(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.project_open = false;
        self.selected = id;
        self.dirty = false;
        let note = self
            .notes
            .iter()
            .find(|note| Some(&note.id) == self.selected.as_ref())
            .cloned();
        self.title.update(cx, |input, cx| {
            input.set_text(
                note.as_ref()
                    .map(|note| note.title.clone())
                    .unwrap_or_default(),
                cx,
            )
        });
        self.body.update(cx, |input, cx| {
            input.set_text(
                note.as_ref()
                    .map(|note| note.body.clone())
                    .unwrap_or_default(),
                cx,
            )
        });
        self.highlight_source(cx);
        if let Some(note) = note.as_ref().filter(|note| self.is_kanban(&note.id)) {
            let body = note.body.clone();
            self.kanban.update(cx, |board, cx| board.load(&body, cx));
        }
        self.body
            .update(cx, |input, cx| input.set_word_wrap(true, cx));
        self.tag
            .update(cx, |input, cx| input.set_text(String::new(), cx));
        self.source = note.as_ref().is_some_and(|note| {
            // Only Markdown has a rendered view; code types are always source.
            self.language_of(&note.id).id != notes::DEFAULT_LANGUAGE
                || self
                    .modes
                    .get(&note.id)
                    .copied()
                    .unwrap_or(note.body.trim().is_empty() && note.title == "Untitled")
        });
        self.update_preview(cx);
        cx.notify();
    }

    fn update_preview(&mut self, cx: &mut Context<Self>) {
        self.document = self.draft(cx).map(|note| {
            cx.new(|_| {
                preview::Preview::new(
                    &note.body,
                    note.source_cwd.as_deref().unwrap_or(&self.cwd),
                    &self.store,
                )
            })
        });
    }

    fn create(&mut self, language: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_rename(cx);
        self.flush(cx);
        if self.dirty {
            return;
        }
        let language = notes::note_type(language);
        let result = locked(&self.store).and_then(|store| {
            let mut note = store.create_note(Some(self.cwd.clone()))?;
            store.set_note_language(&note.id, language)?;
            if language == KANBAN {
                // A board starts empty, under a name of its own.
                let mut upsert = note.upsert(false);
                upsert.title = "Untitled board".into();
                upsert.body = Board::default().to_json();
                note = store.upsert_note(&upsert)?;
            }
            Ok(note)
        });
        match result {
            Ok(note) => {
                self.revision = self.revision.wrapping_add(1);
                let id = note.id.clone();
                if language != notes::DEFAULT_LANGUAGE {
                    self.languages.insert(id.clone(), language.to_owned());
                }
                self.picker = None;
                self.confirm_delete = None;
                self.notes.insert(0, note);
                self.query
                    .update(cx, |input, cx| input.set_text(String::new(), cx));
                self.load_selection(Some(id), cx);
                if language == KANBAN {
                    window.focus(&self.title.focus_handle(cx), cx);
                } else {
                    window.focus(&self.body.focus_handle(cx), cx);
                }
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn delete(&mut self, id: &str, cx: &mut Context<Self>) {
        let selected = self.selected.as_deref() == Some(id);
        if selected {
            self.debounce = None;
        }
        let result = locked(&self.store).and_then(|store| store.delete_note(id));
        match result {
            Ok(()) => {
                self.revision = self.revision.wrapping_add(1);
                self.notes.retain(|note| note.id != id);
                self.modes.remove(id);
                self.languages.remove(id);
                if self.confirm_delete.as_deref() == Some(id) {
                    self.confirm_delete = None;
                }
                if self.renaming.as_deref() == Some(id) {
                    self.renaming = None;
                }
                if self.hovered.as_deref() == Some(id) {
                    self.hovered = None;
                }
                if selected {
                    self.dirty = false;
                    self.error = None;
                    self.load_selection(self.first_shown(), cx);
                } else if !self.dirty {
                    self.error = None;
                }
            }
            Err(error) => {
                if self.confirm_delete.as_deref() == Some(id) {
                    self.confirm_delete = None;
                }
                self.error = Some(error);
            }
        }
        cx.notify();
    }

    fn start_rename(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_rename(cx);
        self.confirm_delete = None;
        let Some(note) = self.notes.iter().find(|note| note.id == id) else {
            cx.notify();
            return;
        };
        let current = if self.selected.as_deref() == Some(id.as_str()) {
            let draft = self.title.read(cx).content.to_string();
            if draft.is_empty() {
                note.title.clone()
            } else {
                draft
            }
        } else {
            note.title.clone()
        };
        self.rename.update(cx, |input, cx| {
            input.set_text(current, cx);
            let length = input.content.len();
            input.select_range(0..length, cx);
        });
        self.renaming = Some(id);
        window.focus(&self.rename.focus_handle(cx), cx);
        cx.notify();
    }

    fn start_delete(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_rename(cx);
        if self.rename.focus_handle(cx).is_focused(window) || window.focused(cx).is_none() {
            window.focus(&self.query.focus_handle(cx), cx);
        }
        self.confirm_delete = Some(id);
        cx.notify();
    }

    fn cancel_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming = None;
        if self.rename.focus_handle(cx).is_focused(window) {
            window.focus(&self.query.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn commit_rename(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.renaming.take() else {
            return;
        };
        let next = self.rename.read(cx).content.trim().to_owned();
        let Some(note) = self.notes.iter().find(|note| note.id == id).cloned() else {
            cx.notify();
            return;
        };
        let selected = self.selected.as_deref() == Some(id.as_str());
        if next.is_empty()
            || (next == note.title && (!selected || self.title.read(cx).content.trim() == next))
        {
            cx.notify();
            return;
        }
        if selected {
            let previous_title = self.title.read(cx).content.to_string();
            let was_dirty = self.dirty;
            self.title.update(cx, |input, cx| input.set_text(next, cx));
            self.flush(cx);
            if self.dirty {
                let reason = self
                    .error
                    .take()
                    .map(|error| {
                        error
                            .strip_prefix("Could not save note: ")
                            .unwrap_or(&error)
                            .to_owned()
                    })
                    .unwrap_or_else(|| "Unknown error".into());
                self.title
                    .update(cx, |input, cx| input.set_text(previous_title, cx));
                if !was_dirty {
                    self.dirty = false;
                    self.debounce = None;
                }
                self.error = Some(format!("Could not rename note: {reason}"));
                cx.notify();
            }
            return;
        }
        let mut upsert = note.upsert(true);
        upsert.title = next;
        match locked(&self.store).and_then(|store| store.upsert_note(&upsert)) {
            Ok(saved) => {
                self.revision = self.revision.wrapping_add(1);
                self.notes.retain(|note| note.id != saved.id);
                self.notes.push(saved);
                self.notes
                    .sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(a.id.cmp(&b.id)));
                if !self.dirty {
                    self.error = None;
                }
            }
            Err(error) => self.error = Some(format!("Could not rename note: {error}")),
        }
        cx.notify();
    }

    fn add_tag(&mut self, cx: &mut Context<Self>) {
        let text = self
            .tag
            .read(cx)
            .content
            .trim()
            .trim_end_matches(',')
            .to_owned();
        if text.is_empty() {
            return;
        }
        self.tag
            .update(cx, |input, cx| input.set_text(String::new(), cx));
        if let Some(note) = self
            .notes
            .iter_mut()
            .find(|note| Some(&note.id) == self.selected.as_ref())
        {
            let tags = notes::normalize_tags(&[note.tags.clone(), vec![text]].concat());
            if tags != note.tags {
                note.tags = tags;
                self.edited(cx);
            }
        }
    }

    fn remove_tag(&mut self, tag: &str, cx: &mut Context<Self>) {
        if let Some(note) = self
            .notes
            .iter_mut()
            .find(|note| Some(&note.id) == self.selected.as_ref())
        {
            note.tags.retain(|saved| saved != tag);
            self.edited(cx);
        }
    }

    fn move_project(&mut self, path: String, cx: &mut Context<Self>) {
        if let Some(note) = self
            .notes
            .iter_mut()
            .find(|note| Some(&note.id) == self.selected.as_ref())
        {
            note.source_cwd = Some(path);
            self.revision = self.revision.wrapping_add(1);
            self.dirty = true;
            self.persist(false, cx);
            self.update_preview(cx);
        }
        self.project_open = false;
        cx.notify();
    }

    fn add_images(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() || self.image_busy {
            return;
        }
        let Some(id) = self.selected.clone() else {
            return;
        };
        let range = if self.source {
            self.body.read(cx).selection_range()
        } else {
            let length = self.body.read(cx).content.len();
            length..length
        };
        let store = self.store.clone();
        self.image_busy = true;
        self.image_drag = false;
        let work = cx.background_executor().spawn(async move {
            let store = locked(&store)?;
            let mut images = Vec::new();
            let mut failure = None;
            for path in paths {
                match store.save_note_image(&id, &path) {
                    Ok(image) => images.push(image),
                    Err(error) => failure = Some(error),
                }
            }
            if images.is_empty() {
                return Err(
                    failure.unwrap_or_else(|| "Drop a PNG, JPG, GIF, WebP, or SVG image.".into())
                );
            }
            Ok((id, images))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.image_busy = false;
                match result {
                    Ok((id, images)) => {
                        let block = images
                            .iter()
                            .map(notes::image_markdown)
                            .collect::<Vec<_>>()
                            .join("\n\n");
                        if this.selected.as_deref() == Some(&id) {
                            let text = this.body.read(cx).content.to_string();
                            let from = range.start.min(text.len());
                            let to = range.end.max(from).min(text.len());
                            let range = if text.is_char_boundary(from) && text.is_char_boundary(to)
                            {
                                from..to
                            } else {
                                text.len()..text.len()
                            };
                            let before = &text[..range.start];
                            let after = &text[range.end..];
                            let leading = if before.is_empty() || before.ends_with("\n\n") {
                                ""
                            } else if before.ends_with('\n') {
                                "\n"
                            } else {
                                "\n\n"
                            };
                            let trailing = if after.is_empty() || after.starts_with("\n\n") {
                                ""
                            } else if after.starts_with('\n') {
                                "\n"
                            } else {
                                "\n\n"
                            };
                            let insert = format!("{leading}{block}{trailing}");
                            let cursor = leading.len() + block.len();
                            this.body.update(cx, |input, cx| {
                                input.replace_bytes(range, &insert, cursor, cx)
                            });
                            this.edited(cx);
                            this.update_preview(cx);
                            if this.source {
                                window.focus(&this.body.focus_handle(cx), cx);
                            }
                        } else if let Some(note) = this.notes.iter_mut().find(|note| note.id == id)
                        {
                            this.revision = this.revision.wrapping_add(1);
                            // Finish a drop on its original note after navigation.
                            note.body = format!(
                                "{}{}{}",
                                note.body,
                                if note.body.is_empty() || note.body.ends_with("\n\n") {
                                    ""
                                } else {
                                    "\n\n"
                                },
                                block
                            );
                            let update = note.upsert(false);
                            if let Err(error) =
                                locked(&this.store).and_then(|store| store.upsert_note(&update))
                            {
                                this.error = Some(error);
                            }
                        }
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn open_picker(&mut self, picker: Picker, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker == Some(picker) {
            self.picker = None;
        } else {
            self.picker = Some(picker);
            self.project_open = false;
            self.language_query
                .update(cx, |input, cx| input.set_text(String::new(), cx));
            window.focus(&self.language_query.focus_handle(cx), cx);
        }
        cx.notify();
    }

    /// What choosing a language does: start a note of that type, or retype the open one.
    fn pick_language(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        match self.picker {
            Some(Picker::New) => self.create(id, window, cx),
            Some(Picker::Change) => self.set_language(id, cx),
            None => {}
        }
    }

    fn set_language(&mut self, id: &str, cx: &mut Context<Self>) {
        self.picker = None;
        let Some(note) = self.selected.clone() else {
            return;
        };
        let id = notes::language(id).id;
        if self.language_of(&note).id == id {
            cx.notify();
            return;
        }
        match locked(&self.store).and_then(|store| store.set_note_language(&note, id)) {
            Ok(()) => {
                if id == notes::DEFAULT_LANGUAGE {
                    self.languages.remove(&note);
                } else {
                    self.languages.insert(note.clone(), id.to_owned());
                }
                self.source = id != notes::DEFAULT_LANGUAGE
                    || self.modes.get(&note).copied().unwrap_or(false);
                self.body.update(cx, |input, cx| {
                    input.set_editor_analysis(crate::editor_analysis::Analysis::default(), cx)
                });
                self.highlight_source(cx);
                self.update_preview(cx);
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    /// The small arrow beside "+": a note of another type than Markdown.
    fn new_type_button(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .relative()
            .child(self.new_anchor.probe())
            .child(
                icon_button("create-note-typed", "New note of a type…", "chevron-down")
                    .debug_selector(|| "create-note-typed".into())
                    .when(self.picker == Some(Picker::New), |d| d.bg(content(0.08)))
                    .on_click(
                        cx.listener(|this, _, window, cx| {
                            this.open_picker(Picker::New, window, cx)
                        }),
                    ),
            )
            .into_any_element()
    }

    /// The filterable list of note types, as the IDE's "New Scratch File" is.
    fn language_picker(&self, picker: Picker, cx: &mut Context<Self>) -> AnyElement {
        let query = self.language_query.read(cx).content.to_string();
        let current = self.current_language().id;
        let weak = cx.weak_entity();
        let anchor = match picker {
            Picker::New => self.new_anchor.clone(),
            Picker::Change => self.change_anchor.clone(),
        };
        popover("note-language-picker", Anchor::Slot(anchor))
            .width(260.)
            .max_height(380.)
            .on_dismiss(move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.picker = None;
                    cx.notify();
                });
            })
            .child(
                div()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .px_2()
                            .text_size(px(11.))
                            .text_color(content(0.45))
                            .child(if picker == Picker::New {
                                "New note"
                            } else {
                                "Note type"
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .py_1()
                            .child(icon("search", 12.))
                            .child(div().flex_1().min_w_0().child(self.language_query.clone())),
                    )
                    .children((picker == Picker::New).then(|| {
                        div().flex().flex_col().children(
                            notes::matching_board_types(&query)
                                .into_iter()
                                .map(|(id, label)| {
                                    div()
                                        .id(SharedString::from(format!("note-type-{id}")))
                                        .debug_selector(move || format!("note-type-{id}"))
                                        .role(Role::Button)
                                        .aria_label(label)
                                        .h(px(30.))
                                        .px_2()
                                        .rounded_md()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .text_size(px(13.))
                                        .cursor_pointer()
                                        .hover(|style| style.bg(content(0.08)))
                                        .child(icon("kanban", 16.).text_color(content(0.7)))
                                        .child(div().flex_1().child(label))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.create(id, window, cx)
                                        }))
                                }),
                        )
                    }))
                    .child(
                        div()
                            .id("note-language-results")
                            .min_h_0()
                            .max_h(px(300.))
                            .overflow_y_scroll()
                            .children(notes::matching_languages(&query).into_iter().map(
                                |language| {
                                    let id = language.id;
                                    let selected = picker == Picker::Change && id == current;
                                    div()
                                        .id(SharedString::from(format!("note-language-{id}")))
                                        .debug_selector(move || format!("note-language-{id}"))
                                        .role(Role::Button)
                                        .aria_label(language.label)
                                        .aria_selected(selected)
                                        .h(px(30.))
                                        .px_2()
                                        .rounded_md()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .text_size(px(13.))
                                        .cursor_pointer()
                                        .when(selected, |d| d.bg(content(0.1)))
                                        .hover(|style| style.bg(content(0.08)))
                                        .child(crate::activity::file_icon(
                                            &format!("note.{}", language.extension),
                                            16.,
                                        ))
                                        .child(div().flex_1().child(language.label))
                                        .when(language.id == notes::DEFAULT_LANGUAGE, |d| {
                                            d.child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(content(0.4))
                                                    .child("default"),
                                            )
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.pick_language(id, window, cx)
                                        }))
                                },
                            )),
                    ),
            )
            .into_any_element()
    }

    fn project_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let query = self.project_query.read(cx).content.to_lowercase();
        let mut projects = self.projects.clone();
        if notes::is_project(&self.cwd) {
            projects.insert(0, self.cwd.clone());
        }
        for note in &self.notes {
            if let Some(path) = note
                .source_cwd
                .as_ref()
                .filter(|path| notes::is_project(path))
            {
                projects.push(path.clone());
            }
        }
        let mut seen = std::collections::HashSet::new();
        projects.retain(|path| seen.insert(path.clone()) && path.to_lowercase().contains(&query));
        let weak = cx.weak_entity();
        popover(
            "note-project-picker",
            Anchor::Slot(self.project_anchor.clone()),
        )
        .width(300.)
        .max_height(340.)
        .on_dismiss(move |_, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.project_open = false;
                cx.notify();
            });
        })
        .child(
            div()
                .p_2()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().px_2().py_1().child(self.project_query.clone()))
                .child(
                    div()
                        .id("note-no-project")
                        .role(Role::Button)
                        .aria_label("No project")
                        .px_2()
                        .py_1p5()
                        .rounded_md()
                        .text_size(px(12.))
                        .hover(|style| style.bg(content(0.08)))
                        .child("No project")
                        .on_click(cx.listener(|this, _, _, cx| this.move_project("~".into(), cx))),
                )
                .child(
                    div()
                        .id("note-project-results")
                        .min_h_0()
                        .overflow_y_scroll()
                        .children(projects.into_iter().enumerate().map(|(ix, path)| {
                            let name = project_name(&path);
                            div()
                                .id(("note-project", ix))
                                .role(Role::Button)
                                .aria_label(path.clone())
                                .px_2()
                                .py_1p5()
                                .rounded_md()
                                .text_size(px(12.))
                                .hover(|style| style.bg(content(0.08)))
                                .child(name)
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(10.))
                                        .text_color(content(0.4))
                                        .child(path.clone()),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.move_project(path.clone(), cx)
                                }))
                        })),
                ),
        )
        .into_any_element()
    }

    fn detail(&mut self, note: Note, cx: &mut Context<Self>) -> AnyElement {
        let is_kanban = self.is_kanban(&note.id);
        let is_monday = self.is_monday(&note.id);
        // A board reads as Markdown checklists everywhere outside its view.
        let body = if is_kanban {
            Board::parse(&note.body).to_markdown(&note.title)
        } else {
            note.body.clone()
        };
        let source = note.source_session_id.clone();
        let can_add = if is_kanban {
            !Board::parse(&note.body).tasks.is_empty()
        } else {
            !is_monday && !body.trim().is_empty()
        };
        let project = div()
            .relative()
            .id("note-move-project")
            .role(Role::Button)
            .aria_label("Move note to project")
            .rounded_md()
            .px_1p5()
            .py_1()
            .hover(|style| style.bg(content(0.08)))
            .child(self.project_anchor.probe())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        note.source_cwd
                            .as_deref()
                            .map(|path| self.project_mark(path, 12.))
                            .unwrap_or_else(|| icon("folder", 12.).into_any_element()),
                    )
                    .child(note.project_name().unwrap_or_else(|| "No project".into()))
                    .child(icon("chevron-down", 11.)),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.project_open = !this.project_open;
                this.picker = None;
                if this.project_open {
                    this.project_query
                        .update(cx, |input, cx| input.set_text(String::new(), cx));
                    window.focus(&this.project_query.focus_handle(cx), cx);
                }
                cx.notify();
            }));
        let language = self.current_language();
        let is_markdown = language.id == notes::DEFAULT_LANGUAGE;
        let language_chip = div()
            .relative()
            .id("note-language-chip")
            .debug_selector(|| "note-language-chip".into())
            .role(Role::Button)
            .aria_label("Change note type")
            .rounded_md()
            .px_1p5()
            .py_1()
            .cursor_pointer()
            .hover(|style| style.bg(content(0.08)))
            .when(self.picker == Some(Picker::Change), |d| d.bg(content(0.08)))
            .child(self.change_anchor.probe())
            .child(div().flex().items_center().gap_1p5().map(|d| {
                if is_kanban {
                    // A board keeps its type: its body is no text to retype.
                    d.child(icon("kanban", 14.).text_color(content(0.7)))
                        .child("Kanban")
                } else if is_monday {
                    d.child(icon("inbox-monday", 14.).text_color(content(0.7)))
                        .child("monday.com")
                } else {
                    d.child(crate::activity::file_icon(
                        &format!("note.{}", language.extension),
                        14.,
                    ))
                    .child(if is_markdown { "Note" } else { language.label })
                    .child(icon("chevron-down", 11.))
                }
            }))
            .when(!is_kanban && !is_monday, |d| {
                d.on_click(
                    cx.listener(|this, _, window, cx| this.open_picker(Picker::Change, window, cx)),
                )
            });
        let tags = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .text_size(px(11.))
            .child(div().mr(px(2.)).text_color(content(0.45)).child("Tags"))
            .children(note.tags.iter().enumerate().map(|(ix, tag)| {
                let tag = tag.clone();
                div()
                    .h(px(24.))
                    .max_w(px(192.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_md()
                    .bg(content(0.08))
                    .pl_2()
                    .pr_1()
                    .text_color(content(0.7))
                    .child(div().truncate().child(format!("#{tag}")))
                    .child(
                        div()
                            .id(("remove-note-tag", ix))
                            .role(Role::Button)
                            .aria_label(format!("Remove #{tag}"))
                            .size(px(16.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .hover(|style| style.bg(content(0.1)))
                            .child(icon("close", 10.))
                            .on_click(cx.listener(move |this, _, _, cx| this.remove_tag(&tag, cx))),
                    )
            }))
            .when(note.tags.len() < notes::MAX_TAGS, |d| {
                d.child(div().min_w(px(80.)).flex_1().child(self.tag.clone()))
            });
        // Solid ink on the inverted fill: dark text on a light button in dark
        // mode, light text on a dark one in light mode.
        let mut ink = shell_fill();
        ink.a = 1.;
        let danger: gpui::Hsla = gpui::rgb(0xf87171).into();
        let actions = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(
                div()
                    .id("note-add-to-chat")
                    .role(Role::Button)
                    .aria_label("Add to chat")
                    .h(px(28.))
                    .px_3()
                    .rounded_md()
                    .flex()
                    .items_center()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .bg(content(1.))
                    .text_color(ink)
                    .map(|d| {
                        if can_add {
                            d.cursor_pointer()
                                .hover(move |s| s.bg(content(0.85)).text_color(ink))
                        } else {
                            d.opacity(0.4)
                        }
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if can_add {
                            this.flush(cx);
                            if !this.dirty
                                && let Some(mut note) = this.draft(cx)
                            {
                                let language = this.current_language();
                                if this.is_kanban(&note.id) {
                                    note.body = Board::parse(&note.body).to_markdown(&note.title);
                                } else if language.id != notes::DEFAULT_LANGUAGE {
                                    // A code note goes in as a code block, not as prose.
                                    note.body = format!(
                                        "```{}\n{}\n```",
                                        language.extension,
                                        note.body.trim_end()
                                    );
                                }
                                cx.emit(Event::AddToChat(note));
                            }
                        }
                    }))
                    .child("Add to chat"),
            )
            .child(
                div()
                    .id("delete-note")
                    .role(Role::Button)
                    .aria_label("Delete note")
                    .h(px(28.))
                    .px_3()
                    .rounded_md()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(danger)
                    .cursor_pointer()
                    .hover(|style| style.bg(content(0.08)))
                    .child(icon("trash", 14.).text_color(danger))
                    .child("Delete")
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(id) = this.selected.clone() {
                            this.delete(&id, cx);
                        }
                    })),
            )
            .when_some(source, |d, source| {
                d.child(
                    div()
                        .id("note-source-session")
                        .role(Role::Button)
                        .aria_label("Open source conversation")
                        .rounded_md()
                        .px_2()
                        .py_1()
                        .text_size(px(12.))
                        .text_color(content(0.5))
                        .hover(|style| style.bg(content(0.08)))
                        .child("Source conversation")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.flush(cx);
                            if this.dirty {
                                return;
                            }
                            if let Some(id) = locked(&this.store)
                                .ok()
                                .and_then(|store| store.resolve_existing_session_id(&source))
                            {
                                cx.emit(Event::OpenSource(id));
                            } else {
                                this.error = Some("Source conversation no longer exists.".into());
                                cx.notify();
                            }
                        })),
                )
            })
            .child(
                icon_button("copy-note", "Copy note", "response-copy").on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(body.clone()))
                }),
            );
        let tabs = div()
            .id("note-sections")
            .role(Role::TabList)
            .aria_label("Note sections")
            .h(px(36.))
            .flex()
            .items_stretch()
            .gap_4()
            .border_b_1()
            .border_color(content(0.07))
            .children(
                [(false, "Preview"), (true, "Source")].map(|(source, label)| {
                    let tab_id = if source {
                        "note-source"
                    } else {
                        "note-preview"
                    };
                    div()
                        .id(tab_id)
                        .debug_selector(move || tab_id.into())
                        .role(Role::Tab)
                        .aria_label(label)
                        .aria_selected(self.source == source)
                        .flex()
                        .items_center()
                        .text_size(px(12.))
                        .text_color(content(if self.source == source { 1. } else { 0.5 }))
                        .when(self.source == source, |d| {
                            d.border_b_2().border_color(content(1.))
                        })
                        .hover(|style| style.text_color(content(1.)))
                        .child(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.source = source;
                            if let Some(id) = &this.selected {
                                this.modes.insert(id.clone(), source);
                            }
                            if source {
                                window.focus(&this.body.focus_handle(cx), cx);
                            } else {
                                this.flush(cx);
                                this.update_preview(cx);
                            }
                            cx.notify();
                        }))
                }),
            );
        let editor = div()
            .id("note-image-drop-zone")
            .relative()
            .min_h(px(448.))
            .rounded_lg()
            .border_1()
            .border_color(if self.image_drag {
                accent_color()
            } else {
                content(0.)
            })
            .on_drag_move::<ExternalPaths>(cx.listener(
                |this, event: &gpui::DragMoveEvent<ExternalPaths>, _, cx| {
                    this.image_drag = event.bounds.contains(&event.event.position);
                    cx.notify();
                },
            ))
            .on_drag_move::<DraggedFile>(cx.listener(
                |this, event: &gpui::DragMoveEvent<DraggedFile>, _, cx| {
                    this.image_drag = event.bounds.contains(&event.event.position);
                    cx.notify();
                },
            ))
            .on_file_drop_exit(cx.listener(|this, _, _, cx| {
                this.image_drag = false;
                cx.notify();
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.add_images(paths.paths().to_vec(), cx)
            }))
            .on_drop(cx.listener(|this, file: &DraggedFile, _, cx| {
                this.add_images(vec![file.0.clone()], cx)
            }))
            .when(self.source, |d| {
                d.h(px((self.body.read(cx).editor_line_count() as f32 * 20.
                    + 16.)
                    .clamp(448., 2000.)))
                    .child(self.body.clone())
            })
            .when(!self.source, |d| {
                d.when_some(self.document.clone(), |d, preview| d.child(preview))
            })
            .when(self.image_drag || self.image_busy, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded_lg()
                        .bg(pane_fill().opacity(0.9))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.))
                        .text_color(content(0.7))
                        .child(if self.image_busy {
                            "Adding images…"
                        } else {
                            "Drop images here"
                        }),
                )
            });
        let header = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(12.))
                    .text_color(content(0.5))
                    .child(language_chip)
                    .child(div().min_w_0().truncate().child(note.slug.clone()))
                    .child(project),
            )
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title.clone()),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(content(0.5))
                    .child(format!("Updated {}", relative_time(note.updated_at))),
            )
            .child(tags)
            .child(actions);
        if is_kanban || is_monday {
            // The board takes the whole pane, its columns scrolling inside it.
            return div()
                .id("note-detail")
                .flex_1()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex_shrink_0()
                        .px(px(32.))
                        .pt(px(28.))
                        .pb(px(18.))
                        .child(header),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .px(px(24.))
                        .pb(px(20.))
                        .flex()
                        .flex_col()
                        .map(|d| {
                            if is_monday {
                                d.px(px(8.)).child(self.sprint_handoff(cx))
                            } else {
                                d.child(self.kanban.clone())
                            }
                        }),
                )
                // A monday task's card, at the pane's right like the
                // Sprint board's drawer.
                .when(is_kanban, |d| {
                    d.relative().children(self.kanban.read(cx).inspector())
                })
                .into_any_element();
        }
        div()
            .id("note-detail")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(px(20.))
                    .w_full()
                    .max_w(px(1024.))
                    .mx_auto()
                    .p(px(32.))
                    .child(header)
                    .children(is_markdown.then_some(tabs))
                    .child(editor),
            )
            .into_any_element()
    }
    fn note_row(&self, note: &Note, cx: &mut Context<Self>) -> AnyElement {
        let id = note.id.clone();
        let active = self.selected.as_ref() == Some(&id);
        let confirming = self.confirm_delete.as_ref() == Some(&id);
        let renaming = self.renaming.as_ref() == Some(&id);
        let hovered = self.hovered.as_ref() == Some(&id);
        let show_actions = hovered && !confirming && !renaming;
        let row = div()
            .id(SharedString::from(format!("saved-note-{id}")))
            .debug_selector({
                let id = id.clone();
                move || format!("saved-note-{id}")
            })
            .relative()
            .role(Role::Button)
            .aria_label(note.title.clone())
            .aria_selected(active)
            .mb(px(2.))
            .px(px(10.))
            .py_2()
            .rounded_md()
            .text_color(content(0.8))
            .hover(|style| style.bg(content(0.05)))
            .when(active, |d| d.bg(content(0.1)))
            .on_hover(cx.listener({
                let id = id.clone();
                move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.hovered = Some(id.clone());
                    } else if this.hovered.as_ref() == Some(&id) {
                        this.hovered = None;
                    }
                    cx.notify();
                }
            }))
            .on_click(cx.listener({
                let id = id.clone();
                move |this, _, _, cx| this.select(id.clone(), cx)
            }));
        if confirming {
            let danger: gpui::Hsla = gpui::rgb(0xf87171).into();
            return row
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(content(0.9))
                        .child("Delete this note?"),
                )
                .child(
                    div()
                        .mt_2()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .id("note-row-delete-yes")
                                .debug_selector({
                                    let id = id.clone();
                                    move || format!("note-row-delete-yes-{id}")
                                })
                                .role(Role::Button)
                                .aria_label("Delete")
                                .h(px(24.))
                                .px_2p5()
                                .rounded_md()
                                .flex()
                                .items_center()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .bg(danger.opacity(0.15))
                                .text_color(danger)
                                .hover(move |style| style.bg(danger.opacity(0.25)))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener({
                                    let id = id.clone();
                                    move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.delete(&id, cx);
                                    }
                                }))
                                .child("Delete"),
                        )
                        .child(
                            div()
                                .id("note-row-delete-no")
                                .debug_selector({
                                    let id = id.clone();
                                    move || format!("note-row-delete-no-{id}")
                                })
                                .role(Role::Button)
                                .aria_label("Keep")
                                .h(px(24.))
                                .px_2p5()
                                .rounded_md()
                                .flex()
                                .items_center()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(content(0.65))
                                .hover(|style| style.bg(content(0.08)).text_color(content(1.)))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.confirm_delete = None;
                                    cx.notify();
                                }))
                                .child("Keep"),
                        ),
                )
                .into_any_element();
        }
        let kanban = self.is_kanban(&note.id);
        let monday = self.is_monday(&note.id);
        let preview = if kanban {
            Board::parse(&note.body).summary()
        } else if monday {
            "Lives in Sprint mode".into()
        } else {
            note.preview()
        };
        let actions = div()
            .absolute()
            .top(px(4.))
            .right(px(6.))
            .flex()
            .items_center()
            .gap(px(2.))
            .child(
                icon_button("note-row-rename", "Rename note", "pencil-edit")
                    .size(px(22.))
                    .debug_selector({
                        let id = id.clone();
                        move || format!("note-row-rename-{id}")
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener({
                        let id = id.clone();
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.start_rename(id.clone(), window, cx);
                        }
                    })),
            )
            .child(
                icon_button("note-row-delete", "Delete note", "trash")
                    .size(px(22.))
                    .debug_selector({
                        let id = id.clone();
                        move || format!("note-row-delete-{id}")
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener({
                        let id = id.clone();
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.start_delete(id.clone(), window, cx);
                        }
                    })),
            );
        row.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(11.))
                .text_color(content(0.45))
                .child(div().flex_1().min_w_0().truncate().when_some(
                    note.project_name(),
                    |d, name| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    self.project_mark(
                                        note.source_cwd.as_deref().unwrap_or(""),
                                        12.,
                                    ),
                                )
                                .child(div().min_w_0().truncate().child(name)),
                        )
                    },
                ))
                .child(
                    div()
                        .flex_shrink_0()
                        .when(show_actions, |d| d.min_w(px(44.)).invisible())
                        .child(relative_time(note.updated_at)),
                ),
        )
        .child(
            div()
                .mt_1()
                .flex()
                .items_center()
                .gap_1p5()
                .child(if kanban {
                    icon("kanban", 14.)
                        .text_color(content(0.7))
                        .into_any_element()
                } else if monday {
                    icon("inbox-monday", 14.)
                        .text_color(content(0.7))
                        .into_any_element()
                } else {
                    crate::activity::file_icon(
                        &format!("note.{}", self.language_of(&note.id).extension),
                        14.,
                    )
                    .into_any_element()
                })
                .child(if renaming {
                    div()
                        .id("note-row-rename-field")
                        .debug_selector({
                            let id = id.clone();
                            move || format!("note-row-rename-field-{id}")
                        })
                        .flex_1()
                        .min_w_0()
                        .px_1()
                        .rounded_sm()
                        .border_1()
                        .border_color(content(0.2))
                        .bg(content(0.05))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(content(1.))
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(self.rename.clone())
                        .into_any_element()
                } else {
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(content(1.))
                        .child(note.title.clone())
                        .into_any_element()
                }),
        )
        .when(!preview.is_empty(), |d| {
            d.child(
                div()
                    .mt_1()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(content(0.45))
                    .child(preview),
            )
        })
        .when(!note.tags.is_empty(), |d| {
            d.child(
                div()
                    .mt_1p5()
                    .flex()
                    .items_center()
                    .gap_1()
                    .overflow_hidden()
                    .children(note.tags.iter().take(3).map(|tag| {
                        div()
                            .max_w(px(96.))
                            .truncate()
                            .rounded_sm()
                            .bg(content(0.08))
                            .px_1p5()
                            .py(px(2.))
                            .text_size(px(10.))
                            .text_color(content(0.55))
                            .child(format!("#{tag}"))
                    }))
                    .when(note.tags.len() > 3, |d| {
                        d.child(
                            div()
                                .text_size(px(10.))
                                .text_color(content(0.4))
                                .child(format!("+{}", note.tags.len() - 3)),
                        )
                    }),
            )
        })
        .when(show_actions, |d| d.child(actions))
        .into_any_element()
    }
}

impl gpui::Render for Notes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.blurs_bound {
            self.blurs_bound = true;
            self._subscriptions.push(cx.on_blur(
                &self.title.focus_handle(cx),
                window,
                |this, _, cx| this.flush(cx),
            ));
            self._subscriptions.push(cx.on_blur(
                &self.tag.focus_handle(cx),
                window,
                |this, _, cx| this.add_tag(cx),
            ));
            self._subscriptions.push(cx.on_blur(
                &self.rename.focus_handle(cx),
                window,
                |this, _, cx| this.commit_rename(cx),
            ));
        }
        if !cx.has_active_drag() {
            self.image_drag = false;
        }
        let query = self.query.read(cx).content.to_string();
        let visible: Vec<_> = self
            .notes
            .iter()
            .filter(|note| note.matches(&query) && self.shown(note))
            .cloned()
            .collect();
        let scope_toggle = self.scope.is_some().then(|| {
            let all = self.all_projects;
            div()
                .id("notes-all-projects")
                .debug_selector(|| "notes-all-projects".into())
                .role(Role::Switch)
                .aria_label("Show every project's notes")
                .aria_selected(all)
                .flex_shrink_0()
                .px_1p5()
                .py(px(2.))
                .rounded_sm()
                .text_size(px(11.))
                .text_color(content(if all { 0.9 } else { 0.5 }))
                .when(all, |d| d.bg(content(0.1)))
                .hover(|style| style.bg(content(0.08)))
                .cursor_pointer()
                .child("All")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.all_projects = !this.all_projects;
                    this.reselect_shown(cx);
                }))
        });
        let list = div().relative().w(px(self.list_width)).h_full().flex_shrink_0().min_h_0().flex().flex_col().border_r_1().border_color(content(0.07))
            .child(div().h(px(36.)).flex_shrink_0().px_2().flex().items_center().gap_1().border_b_1().border_color(content(0.07)).child(icon("search", 12.))
                .child(div().flex_1().min_w_0().child(self.query.clone()))
                .children(scope_toggle)
                .child(icon_button("create-note", "New note", "plus").debug_selector(|| "create-note".into()).on_click(cx.listener(|this, _, window, cx| this.create(notes::DEFAULT_LANGUAGE, window, cx))))
                .child(icon_button("create-kanban", "New kanban board", "kanban").debug_selector(|| "create-kanban".into()).on_click(cx.listener(|this, _, window, cx| this.create(KANBAN, window, cx))))
                .child(self.new_type_button(cx)))
            .child(div().id("notes-list").role(Role::ListBox).aria_label("Saved notes").flex_1().min_h_0().overflow_y_scroll().p(px(6.))
                .when(visible.is_empty(), |d| d.child(div().px_1p5().py_2().text_size(px(12.)).text_color(content(0.5)).child(if self.loading { "Loading notes…" } else if !query.trim().is_empty() { "No matching notes" } else if self.scope.is_some() && !self.all_projects && !self.notes.is_empty() { "No notes in this project yet. Create one here, or show every project's notes with All." } else { "No notes yet. Save a turn from the transcript, or create one here." })))
                .children(visible.iter().map(|note| self.note_row(note, cx))))
            .child(div().id("resize-notes-list").role(Role::Splitter).aria_label("Resize notes list").absolute().top_0().bottom_0().right(px(-3.)).w(px(6.)).cursor(CursorStyle::ResizeLeftRight).hover(|style| style.bg(content(0.1)))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| { if event.click_count == 2 { this.list_width = 280.; } else { this.resize = Some((event.position.x.as_f32(), this.list_width)); } cx.notify(); })));
        let detail = if let Some(note) = self.draft(cx) {
            self.detail(note, cx)
        } else {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .text_size(px(13.))
                .text_color(content(0.45))
                .child(icon("note", 24.))
                .child("Select a note")
                .into_any_element()
        };
        div()
            .id("notes-view")
            .role(Role::Region)
            .aria_label("Notes")
            .size_full()
            .flex()
            .flex_col()
            .text_color(content(1.))
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                if key == "enter"
                    && this.picker.is_some()
                    && this.language_query.focus_handle(cx).is_focused(window)
                {
                    let query = this.language_query.read(cx).content.to_string();
                    let board = (this.picker == Some(Picker::New) && !query.trim().is_empty())
                        .then(|| {
                            notes::matching_board_types(&query)
                                .first()
                                .map(|(id, _)| *id)
                        })
                        .flatten();
                    if let Some(id) = board {
                        this.create(id, window, cx);
                    } else if let Some(language) = notes::matching_languages(&query).first() {
                        this.pick_language(language.id, window, cx);
                    }
                    cx.stop_propagation();
                } else if key == "enter"
                    && this.renaming.is_some()
                    && this.rename.focus_handle(cx).is_focused(window)
                    && !this.rename.read(cx).is_composing()
                {
                    this.commit_rename(cx);
                    window.focus(&this.query.focus_handle(cx), cx);
                    cx.stop_propagation();
                } else if key == "enter"
                    && this.title.focus_handle(cx).is_focused(window)
                    && !this.title.read(cx).is_composing()
                {
                    this.flush(cx);
                    window.focus(&this.query.focus_handle(cx), cx);
                    cx.stop_propagation();
                } else if key == "escape" {
                    if this.renaming.is_some() {
                        this.cancel_rename(window, cx);
                    } else if this.confirm_delete.is_some() {
                        this.confirm_delete = None;
                    } else if this.kanban.update(cx, |board, cx| board.dismiss(cx)) {
                    } else if this.picker.is_some() {
                        this.picker = None;
                    } else if this.project_open {
                        this.project_open = false;
                    } else {
                        this.flush(cx);
                        if !this.dirty {
                            cx.emit(Event::Close);
                        }
                    }
                    cx.stop_propagation();
                    cx.notify();
                } else if (event.keystroke.modifiers.platform || event.keystroke.modifiers.control)
                    && key == "s"
                {
                    this.flush(cx);
                    cx.stop_propagation();
                } else if (event.keystroke.modifiers.platform || event.keystroke.modifiers.control)
                    && key == "n"
                {
                    this.create(notes::DEFAULT_LANGUAGE, window, cx);
                    cx.stop_propagation();
                } else if key == "backspace"
                    && this.tag.focus_handle(cx).is_focused(window)
                    && this.tag.read(cx).content.is_empty()
                    && let Some(tag) = this.draft(cx).and_then(|note| note.tags.last().cloned())
                {
                    this.remove_tag(&tag, cx);
                }
            }))
            .on_mouse_move(
                cx.listener(|this, event: &gpui::MouseMoveEvent, window, cx| {
                    if let Some((start, width)) = this.resize {
                        this.list_width = (width + event.position.x.as_f32() - start).clamp(
                            240.,
                            420_f32
                                .min(window.viewport_size().width.as_f32() * 0.5)
                                .max(240.),
                        );
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.resize = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.resize = None),
            )
            .child(div().flex_1().min_h_0().flex().child(list).child(detail))
            .when_some(self.error.clone(), |d, error| {
                d.child(
                    div()
                        .id("note-error")
                        .role(Role::Alert)
                        .flex_shrink_0()
                        .px_4()
                        .py_2()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(12.))
                        .text_color(gpui::rgb(0xf87171))
                        .child(div().flex_1().child(error))
                        .child(
                            div()
                                .id("retry-note-save")
                                .role(Role::Button)
                                .aria_label("Retry saving note")
                                .underline()
                                .child("Retry")
                                .on_click(cx.listener(|this, _, _, cx| this.flush(cx))),
                        ),
                )
            })
            .when(self.project_open, |d| d.child(self.project_picker(cx)))
            .when_some(self.picker, |d, picker| {
                d.child(self.language_picker(picker, cx))
            })
    }
}

fn project_name(path: &str) -> String {
    socode_core::files::leaf_name(path)
}
fn relative_time(at: i64) -> String {
    let seconds = (socode_core::time::now_ms() as i64 - at).max(0) / 1000;
    match seconds {
        0..60 => "now".into(),
        60..3600 => format!("{}m", seconds / 60),
        3600..86400 => format!("{}h", seconds / 3600),
        86400..604800 => format!("{}d", seconds / 86400),
        _ => chrono::DateTime::from_timestamp_millis(at)
            .map(|date| date.format("%b %-d").to_string())
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use socode_core::store::Store;
    use std::sync::{Arc, Mutex};

    fn open(cx: &mut TestAppContext) -> gpui::WindowHandle<Notes> {
        let store: Database = Arc::new(Mutex::new(
            Store::open(std::path::Path::new(":memory:")).unwrap(),
        ));
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|cx| {
                    let mut notes = Notes::new(store, cx);
                    notes.set_context("/work".into(), vec!["/work".into()], cx);
                    notes
                })
            })
            .unwrap()
        });
        cx.refresh().unwrap();
        cx.run_until_parked();
        window
    }

    fn filter(window: gpui::WindowHandle<Notes>, visual: &mut VisualTestContext, text: &str) {
        let text = text.to_owned();
        window
            .update(visual, |notes, _, cx| {
                notes
                    .language_query
                    .update(cx, |input, cx| input.set_text(text, cx));
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
    }

    #[gpui::test]
    fn the_plus_button_creates_a_markdown_note_even_in_an_empty_list(cx: &mut TestAppContext) {
        cx.update(input::bind);
        let window = open(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        for expected in 1..=2 {
            let plus = visual.debug_bounds("create-note").expect("the + button");
            visual.simulate_click(plus.center(), Default::default());
            visual.run_until_parked();
            window
                .update(visual, |notes, _, _| {
                    assert_eq!(notes.notes.len(), expected, "error: {:?}", notes.error);
                    let id = notes.selected.clone().unwrap();
                    assert_eq!(notes.language_of(&id).id, notes::DEFAULT_LANGUAGE);
                })
                .unwrap();
        }
    }

    #[gpui::test]
    fn the_new_note_arrow_offers_types_and_the_note_takes_the_chosen_one(cx: &mut TestAppContext) {
        cx.update(|cx| {
            input::bind(cx);
            crate::popover::bind(cx);
        });
        let window = open(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        // A plain "+" is a normal Markdown note.
        window
            .update(visual, |notes, window, cx| {
                notes.create(notes::DEFAULT_LANGUAGE, window, cx)
            })
            .unwrap();
        visual.run_until_parked();
        assert!(
            visual.debug_bounds("note-preview").is_some(),
            "a Markdown note has Preview and Source"
        );
        // The arrow lists the types; choosing one starts a note of that type.
        let arrow = visual.debug_bounds("create-note-typed").unwrap();
        visual.simulate_click(arrow.center(), Default::default());
        visual.run_until_parked();
        assert!(visual.debug_bounds("note-language-markdown").is_some());
        // The list scrolls, so narrow it to reach the row, as typing would.
        filter(window, visual, "pyth");
        let python = visual
            .debug_bounds("note-language-python")
            .expect("the picker lists languages");
        visual.simulate_click(python.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |notes, _, cx| {
                assert_eq!(notes.notes.len(), 2, "error: {:?}", notes.error);
                let id = notes.selected.clone().unwrap();
                assert_eq!(notes.language_of(&id).id, "python");
                assert_eq!(notes.picker, None, "the picker closes");
                assert!(notes.source, "code types are always source");
                assert_eq!(
                    locked(&notes.store).unwrap().note_languages().unwrap()[&id],
                    "python"
                );
                let _ = cx;
            })
            .unwrap();
        assert!(
            visual.debug_bounds("note-preview").is_none(),
            "no rendered view for a code note"
        );
        // The header names the type and retypes the note.
        let chip = visual.debug_bounds("note-language-chip").unwrap();
        visual.simulate_click(chip.center(), Default::default());
        visual.run_until_parked();
        filter(window, visual, "sql");
        let sql = visual.debug_bounds("note-language-sql").unwrap();
        visual.simulate_click(sql.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |notes, _, _| {
                let id = notes.selected.clone().unwrap();
                assert_eq!(notes.language_of(&id).id, "sql");
            })
            .unwrap();
    }

    #[gpui::test]
    fn the_language_filter_narrows_the_list_and_enter_picks_the_first(cx: &mut TestAppContext) {
        cx.update(|cx| {
            input::bind(cx);
            crate::popover::bind(cx);
        });
        let window = open(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let arrow = visual.debug_bounds("create-note-typed").unwrap();
        visual.simulate_click(arrow.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |notes, _, cx| {
                notes
                    .language_query
                    .update(cx, |input, cx| input.set_text("rus".into(), cx));
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        assert!(visual.debug_bounds("note-language-rust").is_some());
        assert!(visual.debug_bounds("note-language-python").is_none());
    }

    #[gpui::test]
    fn a_project_scope_lists_its_notes_and_unfiled_ones_and_all_shows_every_note(
        cx: &mut TestAppContext,
    ) {
        cx.update(input::bind);
        let window = open(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let (a, b) = ("/work/a", "/work/b");
        let ids = window
            .update(visual, |notes, _, _| {
                let store = locked(&notes.store).unwrap();
                [Some(a), Some(b), None]
                    .map(|cwd| store.create_note(cwd.map(Into::into)).unwrap().id)
            })
            .unwrap();
        let shown = |visual: &mut VisualTestContext| {
            window
                .update(visual, |notes, _, _| {
                    let mut shown: Vec<_> = (notes.notes.iter())
                        .filter(|note| notes.shown(note))
                        .map(|note| note.id.clone())
                        .collect();
                    shown.sort();
                    (shown, notes.selected.clone())
                })
                .unwrap()
        };
        let sorted = |mut ids: Vec<String>| {
            ids.sort();
            ids
        };
        window
            .update(visual, |notes, _, cx| {
                notes.set_context(b.into(), vec![a.into(), b.into()], cx);
                notes.set_scope(Some(b.into()), cx);
                notes.refresh(cx);
            })
            .unwrap();
        visual.run_until_parked();
        let (list, selected) = shown(visual);
        assert_eq!(list, sorted(vec![ids[1].clone(), ids[2].clone()]));
        assert!(selected.is_some_and(|id| list.contains(&id)));
        // A's own note was selected nowhere; moving to A selects one of its.
        window
            .update(visual, |notes, _, cx| {
                notes.load_selection(Some(ids[1].clone()), cx);
                notes.set_scope(Some(a.into()), cx);
            })
            .unwrap();
        visual.run_until_parked();
        let (list, selected) = shown(visual);
        assert_eq!(list, sorted(vec![ids[0].clone(), ids[2].clone()]));
        assert!(selected.is_some_and(|id| list.contains(&id)));
        visual.refresh().unwrap();
        visual.run_until_parked();
        let all = visual
            .debug_bounds("notes-all-projects")
            .expect("the All switch");
        visual.simulate_click(all.center(), Default::default());
        visual.run_until_parked();
        assert_eq!(shown(visual).0, sorted(ids.to_vec()));
        // Without a scope every note shows and the switch goes away.
        window
            .update(visual, |notes, _, cx| notes.set_scope(None, cx))
            .unwrap();
        visual.refresh().unwrap();
        visual.run_until_parked();
        assert_eq!(shown(visual).0, sorted(ids.to_vec()));
        assert!(visual.debug_bounds("notes-all-projects").is_none());
    }

    fn board(window: gpui::WindowHandle<Notes>, visual: &mut VisualTestContext) -> Board {
        window
            .update(visual, |notes, _, cx| notes.kanban.read(cx).board().clone())
            .unwrap()
    }

    fn click(visual: &mut VisualTestContext, selector: &str) {
        let bounds = visual
            .debug_bounds(Box::leak(selector.to_owned().into_boxed_str()))
            .unwrap_or_else(|| panic!("{selector} is on screen"));
        visual.simulate_click(bounds.center(), Default::default());
        visual.run_until_parked();
    }

    fn click_at(
        visual: &mut VisualTestContext,
        position: gpui::Point<gpui::Pixels>,
        click_count: usize,
    ) {
        visual.simulate_event(gpui::MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count,
            first_mouse: false,
        });
        visual.simulate_event(gpui::MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count,
        });
        visual.run_until_parked();
    }

    fn double_click(visual: &mut VisualTestContext, selector: &str) {
        let position = visual
            .debug_bounds(Box::leak(selector.to_owned().into_boxed_str()))
            .unwrap_or_else(|| panic!("{selector} is on screen"))
            .center();
        click_at(visual, position, 1);
        click_at(visual, position, 2);
    }

    fn new_board(cx: &mut TestAppContext) -> (gpui::WindowHandle<Notes>, VisualTestContext) {
        cx.update(|cx| {
            input::bind(cx);
            crate::popover::bind(cx);
            cx.set_reduce_motion(true);
        });
        let window = open(cx);
        let mut visual = VisualTestContext::from_window(window.into(), cx);
        visual.simulate_resize(gpui::size(px(1600.), px(900.)));
        click(&mut visual, "create-kanban");
        (window, visual)
    }

    #[gpui::test]
    fn the_kanban_button_starts_a_board_with_blitzits_four_columns(cx: &mut TestAppContext) {
        let (window, mut visual) = new_board(cx);
        let visual = &mut visual;
        window
            .update(visual, |notes, _, _| {
                let id = notes.selected.clone().unwrap();
                assert!(notes.is_kanban(&id), "error: {:?}", notes.error);
                assert_eq!(
                    locked(&notes.store).unwrap().note_languages().unwrap()[&id],
                    KANBAN
                );
                assert_eq!(notes.draft_title(), "Untitled board");
            })
            .unwrap();
        let mut left = px(0.);
        for column in ["backlog", "this-week", "today", "done"] {
            let bounds = visual
                .debug_bounds(Box::leak(
                    format!("kanban-column-{column}").into_boxed_str(),
                ))
                .unwrap_or_else(|| panic!("the {column} column"));
            assert!(bounds.left() > left, "columns run left to right");
            assert!(
                bounds.size.height > px(400.),
                "{column} fills the pane: {bounds:?}"
            );
            left = bounds.left();
        }
        assert!(
            visual.debug_bounds("note-source").is_none(),
            "a board has no Preview or Source"
        );
        assert!(
            visual.debug_bounds("kanban-add-done").is_none(),
            "Done takes no new tasks"
        );
    }

    #[gpui::test]
    fn quick_add_reads_the_estimate_and_column_and_the_board_is_saved(cx: &mut TestAppContext) {
        let (window, mut visual) = new_board(cx);
        let visual = &mut visual;
        click(visual, "kanban-add-backlog");
        assert!(visual.debug_bounds("kanban-add-form-backlog").is_some());
        visual.simulate_input("Write report 1h30m @today");
        visual.simulate_keystrokes("enter");
        visual.run_until_parked();
        visual.simulate_input("Plan");
        let form = visual.debug_bounds("kanban-add-form-backlog").unwrap();
        let confirm = visual.debug_bounds("kanban-add-confirm").unwrap();
        assert!(
            confirm.right() <= form.right(),
            "Confirm stays inside its column"
        );
        click(visual, "kanban-add-confirm");
        let tasks = board(window, visual).tasks;
        assert_eq!(tasks.len(), 2, "{tasks:?}");
        assert_eq!(tasks[0].title, "Write report");
        assert_eq!(tasks[0].column, socode_core::kanban::Column::Today);
        assert_eq!(tasks[0].estimate_min, 90);
        assert_eq!(tasks[1].column, socode_core::kanban::Column::Backlog);
        // Escape closes the form, not the Notes view.
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        assert!(visual.debug_bounds("kanban-add-form-backlog").is_none());
        assert!(visual.debug_bounds("kanban-board").is_some());
        window
            .update(visual, |notes, _, cx| {
                notes.flush(cx);
                let id = notes.selected.clone().unwrap();
                let saved = locked(&notes.store)
                    .unwrap()
                    .list_notes()
                    .unwrap()
                    .into_iter()
                    .find(|note| note.id == id)
                    .unwrap();
                assert_eq!(Board::parse(&saved.body).tasks.len(), 2, "saved as JSON");
                assert_eq!(saved.title, "Untitled board");
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_monday_task_opens_its_card_in_the_inspector_and_starts_from_it(cx: &mut TestAppContext) {
        use socode_core::kanban::{Column, TaskSource};
        let seeded = crate::sprint_board::tests::seed();
        let (window, mut visual) = new_board(cx);
        let visual = &mut visual;
        let started = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
        let entity = window.root(visual).unwrap();
        visual.update({
            let started = started.clone();
            move |_, cx| {
                cx.subscribe(&entity, move |_, event: &Event, _| {
                    if let Event::StartCard { item_id, board_id } = event {
                        started
                            .lock()
                            .unwrap()
                            .push((item_id.clone(), board_id.clone()));
                    }
                })
                .detach()
            }
        });
        let data_dir = seeded.data_dir();
        let (monday, local) = window
            .update(visual, |notes, _, cx| {
                notes.kanban.update(cx, |board, cx| {
                    board.set_context(Some(data_dir), None);
                    let mut next = Board::default();
                    let source = TaskSource {
                        provider: "monday".into(),
                        item_id: "1".into(),
                        board_id: "201".into(),
                        url: "https://team.monday.com/boards/201/pulses/1".into(),
                    };
                    let monday = next.add_from_source("My login task", source, Column::Today, 1);
                    let local = next.add("plain", 0, Column::Today, 1);
                    board.load(&next.to_json(), cx);
                    (monday, local)
                })
            })
            .unwrap();
        visual.run_until_parked();
        let inspected = |visual: &mut VisualTestContext| {
            window
                .update(visual, |notes, _, cx| {
                    notes.kanban.read(cx).inspector().map(|view| {
                        let view = view.read(cx);
                        (
                            view.item_id().to_owned(),
                            view.card().map(|c| c.title.clone()),
                        )
                    })
                })
                .unwrap()
        };
        // A task of its own opens the task dialog, not the inspector.
        click(visual, &format!("kanban-card-{local}"));
        assert_eq!(inspected(visual), None);
        assert!(visual.debug_bounds("sprint-detail").is_none());
        assert!(visual.debug_bounds("kanban-task-dialog").is_some());
        window
            .update(visual, |notes, _, cx| {
                assert!(notes.kanban.update(cx, |board, cx| board.dismiss(cx)));
            })
            .unwrap();
        visual.run_until_parked();
        assert!(visual.debug_bounds("kanban-task-dialog").is_none());
        // The monday task opens its card, read from the cached board.
        click(visual, &format!("kanban-card-{monday}"));
        visual.run_until_parked();
        assert_eq!(
            inspected(visual),
            Some(("1".to_owned(), Some("Fix login redirect".to_owned())))
        );
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("sprint-detail").is_some());
        assert!(visual.debug_bounds("sprint-detail-status").is_some());
        // Its title stays the task's own.
        assert_eq!(
            board(window, visual).task(&monday).unwrap().title,
            "My login task"
        );
        // Start goes to the Start flow with the card's ids.
        click(visual, "sprint-detail-start");
        assert_eq!(
            *started.lock().unwrap(),
            [("1".to_owned(), "201".to_owned())]
        );
        // Escape closes the inspector; the close button does too.
        window
            .update(visual, |notes, _, cx| {
                assert!(notes.kanban.update(cx, |board, cx| board.dismiss(cx)));
            })
            .unwrap();
        assert_eq!(inspected(visual), None);
        click(visual, &format!("kanban-card-{monday}"));
        click(visual, "sprint-detail-close");
        assert_eq!(inspected(visual), None);
    }

    #[gpui::test]
    fn a_card_checks_off_to_done_and_drags_between_columns(cx: &mut TestAppContext) {
        use socode_core::kanban::Column;
        let (window, mut visual) = new_board(cx);
        let visual = &mut visual;
        let (a, b) = window
            .update(visual, |notes, _, cx| {
                notes.kanban.update(cx, |board, cx| {
                    let mut next = Board::default();
                    let a = next.add("first", 30, Column::Today, 1);
                    let b = next.add("second", 0, Column::Today, 1);
                    board.load(&next.to_json(), cx);
                    (a, b)
                })
            })
            .unwrap();
        visual.run_until_parked();
        let card = visual
            .debug_bounds(Box::leak(format!("kanban-card-{a}").into_boxed_str()))
            .unwrap();
        visual.simulate_mouse_move(card.center(), None, Default::default());
        visual.run_until_parked();
        click(visual, &format!("kanban-check-{a}"));
        assert_eq!(board(window, visual).task(&a).unwrap().column, Column::Done);
        assert!(board(window, visual).task(&a).unwrap().done_at.is_some());
        assert!(visual.debug_bounds("kanban-task-dialog").is_none());

        let card = visual
            .debug_bounds(Box::leak(format!("kanban-card-{b}").into_boxed_str()))
            .unwrap();
        let backlog = visual.debug_bounds("kanban-column-backlog").unwrap();
        let to = backlog.center();
        visual.simulate_mouse_down(card.center(), MouseButton::Left, Default::default());
        visual.simulate_mouse_move(
            card.center() + gpui::point(px(12.), px(0.)),
            MouseButton::Left,
            Default::default(),
        );
        visual.run_until_parked();
        visual.simulate_mouse_move(to, MouseButton::Left, Default::default());
        visual.run_until_parked();
        assert!(
            visual.debug_bounds("kanban-placeholder").is_some(),
            "the drop place shows while dragging"
        );
        visual.simulate_mouse_up(to, MouseButton::Left, Default::default());
        visual.run_until_parked();
        assert_eq!(
            board(window, visual).task(&b).unwrap().column,
            Column::Backlog
        );
        assert!(visual.debug_bounds("kanban-placeholder").is_none());
        assert!(visual.debug_bounds("kanban-task-dialog").is_none());
    }

    #[gpui::test]
    fn a_local_card_opens_its_dialog_on_a_single_click(cx: &mut TestAppContext) {
        use socode_core::kanban::Column;
        let (window, mut visual) = new_board(cx);
        let visual = &mut visual;
        let id = window
            .update(visual, |notes, _, cx| {
                notes.kanban.update(cx, |board, cx| {
                    let mut next = Board::default();
                    let id = next.add("Write release notes", 45, Column::Backlog, 1);
                    next.update(&id, None, Some("Cover the new shortcut"), None, None);
                    board.load(&next.to_json(), cx);
                    id
                })
            })
            .unwrap();
        visual.run_until_parked();

        click(visual, &format!("kanban-card-{id}"));
        assert!(visual.debug_bounds("kanban-task-dialog").is_some());
        window
            .update(visual, |notes, window, cx| {
                let kanban = notes.kanban.read(cx);
                assert_eq!(kanban.dialog_title(cx), "Write release notes");
                assert_eq!(kanban.dialog_notes(cx), "Cover the new shortcut");
                assert!(kanban.dialog_title_focused(window, cx));
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_double_click_on_a_local_card_keeps_the_dialog_open_and_preserves_notes(
        cx: &mut TestAppContext,
    ) {
        use socode_core::kanban::Column;
        let (window, mut visual) = new_board(cx);
        let visual = &mut visual;
        let (local, other, under) = window
            .update(visual, |notes, _, cx| {
                notes.kanban.update(cx, |board, cx| {
                    let mut next = Board::default();
                    let local = next.add("Write release notes", 30, Column::Backlog, 1);
                    let other = next.add("Other task", 0, Column::Backlog, 1);
                    // Fill This Week down into the center where the dialog sits.
                    for i in 0..4 {
                        next.add(&format!("Filler {i}"), 0, Column::ThisWeek, 1);
                    }
                    let under = next.add("Under dialog", 0, Column::ThisWeek, 1);
                    board.load(&next.to_json(), cx);
                    (local, other, under)
                })
            })
            .unwrap();
        visual.run_until_parked();

        let local_pos = visual
            .debug_bounds(Box::leak(format!("kanban-card-{local}").into_boxed_str()))
            .unwrap()
            .center();
        double_click(visual, &format!("kanban-card-{local}"));
        let dialog = visual
            .debug_bounds("kanban-task-dialog")
            .expect("dialog is open");
        assert!(
            !dialog.contains(&local_pos),
            "local card sits outside the dialog"
        );
        assert!(board(window, visual).task(&local).is_some());
        window
            .update(visual, |notes, _, cx| {
                assert_eq!(
                    notes.kanban.read(cx).dialog_title(cx),
                    "Write release notes"
                );
            })
            .unwrap();

        // Typing into notes and clicking the card again keeps the typed text.
        click(visual, "kanban-dialog-notes");
        visual.simulate_input("Draft notes");
        visual.run_until_parked();
        click(visual, &format!("kanban-card-{local}"));
        assert!(visual.debug_bounds("kanban-task-dialog").is_some());
        window
            .update(visual, |notes, _, cx| {
                assert_eq!(notes.kanban.read(cx).dialog_notes(cx), "Draft notes");
            })
            .unwrap();

        // A second click of a double click landing on Delete, Cancel or Save does nothing.
        for button in [
            "kanban-dialog-delete",
            "kanban-dialog-cancel",
            "kanban-dialog-save",
        ] {
            let pos = visual.debug_bounds(button).unwrap().center();
            click_at(visual, pos, 2);
            assert!(
                visual.debug_bounds("kanban-task-dialog").is_some(),
                "click_count 2 on {button} must not close the dialog"
            );
            assert!(board(window, visual).task(&local).is_some());
            assert_eq!(board(window, visual).task(&local).unwrap().notes, "");
        }

        // Clicking outside the dialog (another card) closes it without saving.
        click(visual, &format!("kanban-card-{other}"));
        assert!(visual.debug_bounds("kanban-task-dialog").is_none());
        assert_eq!(board(window, visual).task(&local).unwrap().notes, "");

        // A double click on a card sitting under the centered dialog also leaves it open.
        let under_pos = visual
            .debug_bounds(Box::leak(format!("kanban-card-{under}").into_boxed_str()))
            .unwrap()
            .center();
        double_click(visual, &format!("kanban-card-{under}"));
        let dialog = visual
            .debug_bounds("kanban-task-dialog")
            .expect("dialog is open");
        assert!(
            dialog.contains(&under_pos),
            "under card sits beneath the centered dialog: dialog={dialog:?} under={under_pos:?}"
        );
        assert!(board(window, visual).task(&under).is_some());
        window
            .update(visual, |notes, _, cx| {
                assert_eq!(notes.kanban.read(cx).dialog_title(cx), "Under dialog");
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_monday_card_opens_its_inspector_on_click_and_dialog_on_double_click(
        cx: &mut TestAppContext,
    ) {
        use socode_core::kanban::{Column, TaskSource};
        let seeded = crate::sprint_board::tests::seed();
        let (window, mut visual) = new_board(cx);
        let visual = &mut visual;
        let data_dir = seeded.data_dir();
        let monday = window
            .update(visual, |notes, _, cx| {
                notes.kanban.update(cx, |board, cx| {
                    board.set_context(Some(data_dir), None);
                    let mut next = Board::default();
                    let source = TaskSource {
                        provider: "monday".into(),
                        item_id: "1".into(),
                        board_id: "201".into(),
                        url: "https://team.monday.com/boards/201/pulses/1".into(),
                    };
                    let monday = next.add_from_source("My login task", source, Column::Backlog, 1);
                    board.load(&next.to_json(), cx);
                    monday
                })
            })
            .unwrap();
        visual.run_until_parked();

        click(visual, &format!("kanban-card-{monday}"));
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("sprint-detail").is_some());
        assert!(visual.debug_bounds("kanban-task-dialog").is_none());

        double_click(visual, &format!("kanban-card-{monday}"));
        assert!(visual.debug_bounds("kanban-task-dialog").is_some());
        window
            .update(visual, |notes, _, cx| {
                assert_eq!(notes.kanban.read(cx).dialog_title(cx), "My login task");
            })
            .unwrap();
    }

    #[gpui::test]
    fn dragging_a_local_card_moves_it_without_opening_the_dialog(cx: &mut TestAppContext) {
        use socode_core::kanban::Column;
        let (window, mut visual) = new_board(cx);
        let visual = &mut visual;
        let id = window
            .update(visual, |notes, _, cx| {
                notes.kanban.update(cx, |board, cx| {
                    let mut next = Board::default();
                    let id = next.add("Drag me", 0, Column::Today, 1);
                    board.load(&next.to_json(), cx);
                    id
                })
            })
            .unwrap();
        visual.run_until_parked();

        let card = visual
            .debug_bounds(Box::leak(format!("kanban-card-{id}").into_boxed_str()))
            .unwrap();
        let backlog = visual.debug_bounds("kanban-column-backlog").unwrap();
        let to = backlog.center();
        visual.simulate_mouse_down(card.center(), MouseButton::Left, Default::default());
        visual.simulate_mouse_move(
            card.center() + gpui::point(px(12.), px(0.)),
            MouseButton::Left,
            Default::default(),
        );
        visual.run_until_parked();
        visual.simulate_mouse_move(to, MouseButton::Left, Default::default());
        visual.run_until_parked();
        visual.simulate_mouse_up(to, MouseButton::Left, Default::default());
        visual.run_until_parked();

        assert_eq!(
            board(window, visual).task(&id).unwrap().column,
            Column::Backlog
        );
        assert!(visual.debug_bounds("kanban-task-dialog").is_none());
    }

    #[gpui::test]
    fn clicking_the_inline_time_field_opens_no_dialog(cx: &mut TestAppContext) {
        use socode_core::kanban::Column;
        let (window, mut visual) = new_board(cx);
        let visual = &mut visual;
        let id = window
            .update(visual, |notes, _, cx| {
                notes.kanban.update(cx, |board, cx| {
                    let mut next = Board::default();
                    let id = next.add("Timed task", 30, Column::Today, 1);
                    board.load(&next.to_json(), cx);
                    id
                })
            })
            .unwrap();
        visual.run_until_parked();

        let card = visual
            .debug_bounds(Box::leak(format!("kanban-card-{id}").into_boxed_str()))
            .unwrap();
        visual.simulate_mouse_move(card.center(), None, Default::default());
        visual.run_until_parked();

        click(visual, &format!("kanban-estimate-{id}"));
        assert!(visual.debug_bounds("kanban-time-edit").is_some());
        assert!(visual.debug_bounds("kanban-task-dialog").is_none());

        click(visual, "kanban-time-edit");
        assert!(visual.debug_bounds("kanban-time-edit").is_some());
        assert!(visual.debug_bounds("kanban-task-dialog").is_none());
    }

    #[gpui::test]
    fn task_dialog_opens_long_notes_at_the_top(cx: &mut TestAppContext) {
        use socode_core::kanban::Column;
        let (window, mut visual) = new_board(cx);
        let visual = &mut visual;
        let title = "Review prompt";
        let long_notes = format!(
            "# Fix: kanban dialog notes\n{}",
            "Line of task notes.\n".repeat(40)
        );
        let task_id = window
            .update(visual, |notes, _, cx| {
                notes.kanban.update(cx, |board, cx| {
                    let mut next = Board::default();
                    let id = next.add(title, 30, Column::Backlog, 1);
                    next.update(&id, None, Some(&long_notes), None, None);
                    board.load(&next.to_json(), cx);
                    id
                })
            })
            .unwrap();
        visual.run_until_parked();
        window
            .update(visual, |notes, window, cx| {
                notes.kanban.update(cx, |board, cx| {
                    board.open_dialog(task_id.clone(), window, cx)
                });
            })
            .unwrap();
        visual.run_until_parked();
        assert!(visual.debug_bounds("kanban-task-dialog").is_some());
        let top_anchor = window
            .update(visual, |notes, window, cx| {
                let board = notes.kanban.read(cx);
                let (dialog_title, dialog_notes) = board.dialog_fields();
                assert!(dialog_title.focus_handle(cx).is_focused(window));
                assert_eq!(dialog_title.read(cx).selection_range(), 0..0);
                assert_eq!(dialog_notes.read(cx).selection_range(), 0..0);
                dialog_notes.read(cx).cursor_anchor().expect("notes caret")
            })
            .unwrap();
        // Moving the caret to the end scrolls the field down, proving the notes overflow.
        let end = long_notes.len();
        window
            .update(visual, |notes, _, cx| {
                let (_, dialog_notes) = notes.kanban.read(cx).dialog_fields();
                let dialog_notes = dialog_notes.clone();
                dialog_notes.update(cx, |input, cx| input.select_range(end..end, cx));
            })
            .unwrap();
        visual.run_until_parked();
        let bottom_anchor = window
            .update(visual, |notes, _, cx| {
                let (_, dialog_notes) = notes.kanban.read(cx).dialog_fields();
                dialog_notes.read(cx).cursor_anchor().expect("notes caret")
            })
            .unwrap();
        assert!(
            bottom_anchor.origin.y - top_anchor.origin.y > px(200.),
            "caret at end should sit near the bottom of the field: top={top_anchor:?}, bottom={bottom_anchor:?}"
        );
        // Reopening the dialog starts at the top again.
        window
            .update(visual, |notes, window, cx| {
                notes.kanban.update(cx, |board, cx| {
                    board.open_dialog(task_id.clone(), window, cx)
                });
            })
            .unwrap();
        visual.run_until_parked();
        window
            .update(visual, |notes, _, cx| {
                let (_, dialog_notes) = notes.kanban.read(cx).dialog_fields();
                assert_eq!(dialog_notes.read(cx).selection_range(), 0..0);
                let reopened = dialog_notes.read(cx).cursor_anchor().expect("notes caret");
                assert_eq!(reopened.origin.y, top_anchor.origin.y);
            })
            .unwrap();
    }

    #[gpui::test]
    fn task_dialog_wraps_long_title_and_opens_at_the_start(cx: &mut TestAppContext) {
        use socode_core::kanban::Column;
        let (window, mut visual) = new_board(cx);
        let visual = &mut visual;
        let long_title = "Investigate why leaving full screen makes every label in the sidebar and notes pane take up to a full second before repainting on macOS displays with mixed refresh rates and high pixel density";
        let capped_title =
            "Long task title words that wrap over more than six lines in the dialog "
                .repeat(7)
                .trim()
                .to_owned();
        let short_title = "Short title";
        let (long_id, capped_id, short_id) = window
            .update(visual, |notes, _, cx| {
                notes.kanban.update(cx, |board, cx| {
                    let mut next = Board::default();
                    let long_id = next.add(long_title, 30, Column::Backlog, 1);
                    let capped_id = next.add(&capped_title, 30, Column::Backlog, 2);
                    let short_id = next.add(short_title, 15, Column::Backlog, 3);
                    board.load(&next.to_json(), cx);
                    (long_id, capped_id, short_id)
                })
            })
            .unwrap();
        visual.run_until_parked();

        // A long title wraps onto multiple lines and opens at its first word.
        window
            .update(visual, |notes, window, cx| {
                notes.kanban.update(cx, |board, cx| {
                    board.open_dialog(long_id.clone(), window, cx)
                });
            })
            .unwrap();
        visual.run_until_parked();
        assert!(visual.debug_bounds("kanban-task-dialog").is_some());
        let (top_anchor, long_bounds) = window
            .update(visual, |notes, window, cx| {
                let (dialog_title, _) = notes.kanban.read(cx).dialog_fields();
                assert!(dialog_title.focus_handle(cx).is_focused(window));
                let title = dialog_title.read(cx);
                assert_eq!(title.selection_range(), 0..0);
                let bounds = title.bounds().expect("title bounds");
                let anchor = title.cursor_anchor().expect("title caret");
                assert_eq!(anchor.origin, bounds.origin);
                assert!(
                    bounds.size.height > px(24.),
                    "long title should wrap past one line: {bounds:?}"
                );
                (anchor, bounds)
            })
            .unwrap();
        let end = long_title.len();
        window
            .update(visual, |notes, _, cx| {
                let (dialog_title, _) = notes.kanban.read(cx).dialog_fields();
                let dialog_title = dialog_title.clone();
                dialog_title.update(cx, |input, cx| input.select_range(end..end, cx));
            })
            .unwrap();
        visual.run_until_parked();
        let end_anchor = window
            .update(visual, |notes, _, cx| {
                let (dialog_title, _) = notes.kanban.read(cx).dialog_fields();
                dialog_title.read(cx).cursor_anchor().expect("title caret")
            })
            .unwrap();
        assert!(
            end_anchor.origin.y > top_anchor.origin.y,
            "caret at end should sit on a lower wrapped line: top={top_anchor:?}, end={end_anchor:?}, bounds={long_bounds:?}"
        );

        // A very long title caps at six lines, opens at its first line, and keeps Save visible.
        window
            .update(visual, |notes, window, cx| {
                notes.kanban.update(cx, |board, cx| {
                    board.open_dialog(capped_id.clone(), window, cx)
                });
            })
            .unwrap();
        visual.run_until_parked();
        window
            .update(visual, |notes, window, cx| {
                let (dialog_title, _) = notes.kanban.read(cx).dialog_fields();
                assert!(dialog_title.focus_handle(cx).is_focused(window));
                let title = dialog_title.read(cx);
                assert_eq!(title.selection_range(), 0..0);
                let bounds = title.bounds().expect("title bounds");
                let anchor = title.cursor_anchor().expect("title caret");
                assert_eq!(anchor.origin, bounds.origin);
                assert_eq!(bounds.size.height, px(24. * 6.));
            })
            .unwrap();
        assert!(visual.debug_bounds("kanban-dialog-save").is_some());

        // A short title stays one line tall.
        window
            .update(visual, |notes, window, cx| {
                notes.kanban.update(cx, |board, cx| {
                    board.open_dialog(short_id.clone(), window, cx)
                });
            })
            .unwrap();
        visual.run_until_parked();
        window
            .update(visual, |notes, window, cx| {
                let (dialog_title, _) = notes.kanban.read(cx).dialog_fields();
                assert!(dialog_title.focus_handle(cx).is_focused(window));
                let title = dialog_title.read(cx);
                assert_eq!(title.selection_range(), 0..0);
                assert_eq!(title.bounds().expect("title bounds").size.height, px(24.));
            })
            .unwrap();
    }

    #[gpui::test]
    fn hovering_a_kanban_card_shows_its_action_strip_and_opens_notes(cx: &mut TestAppContext) {
        use socode_core::kanban::Column;
        let (window, mut visual) = new_board(cx);
        let visual = &mut visual;
        let title =
            "Leaving full screen delays text updates by up to a full second across open panes";
        let id = window
            .update(visual, |notes, _, cx| {
                notes.kanban.update(cx, |board, cx| {
                    let mut next = Board::default();
                    let id = next.add(title, 30, Column::Backlog, 1);
                    board.load(&next.to_json(), cx);
                    id
                })
            })
            .unwrap();
        visual.run_until_parked();

        let actions_selector = Box::leak(format!("kanban-actions-{id}").into_boxed_str());
        let card_selector = Box::leak(format!("kanban-card-{id}").into_boxed_str());
        assert!(visual.debug_bounds(actions_selector).is_none());

        let card = visual.debug_bounds(card_selector).expect("backlog card");
        visual.simulate_mouse_move(card.center(), None, Default::default());
        visual.run_until_parked();

        let card = visual.debug_bounds(card_selector).expect("hovered card");
        let strip = visual
            .debug_bounds(actions_selector)
            .expect("action strip appears on hover");
        assert!(
            strip.left() >= card.left()
                && strip.right() <= card.right()
                && strip.top() >= card.top()
                && strip.bottom() <= card.bottom(),
            "action strip lies inside the card: strip={strip:?}, card={card:?}"
        );

        click(visual, "kanban-notes");
        assert!(visual.debug_bounds("kanban-task-dialog").is_some());
        window
            .update(visual, |notes, _, cx| {
                assert_eq!(notes.kanban.read(cx).dialog_title(cx), title);
                assert!(notes.kanban.update(cx, |board, cx| board.dismiss(cx)));
            })
            .unwrap();
        visual.run_until_parked();
        assert!(visual.debug_bounds("kanban-task-dialog").is_none());

        let away = visual
            .debug_bounds("kanban-column-done")
            .expect("done column")
            .center();
        visual.simulate_mouse_move(away, None, Default::default());
        visual.run_until_parked();
        assert!(
            visual.debug_bounds(actions_selector).is_none(),
            "moving the pointer away hides the action strip"
        );
    }

    #[gpui::test]
    fn an_old_monday_note_opens_sprint_mode_and_the_type_is_gone(cx: &mut TestAppContext) {
        let (window, mut visual) = new_board(cx);
        let visual = &mut visual;
        let opened = Arc::new(Mutex::new(Vec::<MondayNote>::new()));
        let entity = window.root(visual).unwrap();
        visual.update({
            let opened = opened.clone();
            move |_, cx| {
                cx.subscribe(&entity, move |_, event: &Event, _| {
                    if let Event::OpenSprintBoard(note) = event {
                        opened.lock().unwrap().push(note.clone());
                    }
                })
                .detach()
            }
        });
        // A monday note as an earlier version saved it.
        let (kanban, monday) = window
            .update(visual, |notes, _, _| {
                let kanban = notes.selected.clone().unwrap();
                let store = locked(&notes.store).unwrap();
                let note = store.create_note(Some("/work".into())).unwrap();
                store.set_note_language(&note.id, MONDAY).unwrap();
                let mut upsert = note.upsert(false);
                upsert.title = "Sprint".into();
                upsert.body =
                    r#"{"board":"9","boardName":"Sprint","groupBy":"status","mine":true}"#.into();
                let monday = store.upsert_note(&upsert).unwrap().id;
                (kanban, monday)
            })
            .unwrap();
        visual.run_until_parked();
        window
            .update(visual, |notes, _, cx| notes.reload_note(&monday, cx))
            .unwrap();
        window
            .update(visual, |notes, _, cx| notes.select(monday.clone(), cx))
            .unwrap();
        visual.run_until_parked();
        {
            let opened = opened.lock().unwrap();
            assert_eq!(opened.len(), 1, "opening the note opens Sprint mode");
            assert_eq!(
                (opened[0].board.as_str(), opened[0].mine),
                ("9", true),
                "on its board"
            );
        }
        // The note itself is one line leading there.
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("monday-note-board-picker").is_none());
        click(visual, "monday-note-handoff");
        assert_eq!(opened.lock().unwrap().len(), 2);
        window
            .update(visual, |notes, _, cx| notes.select(kanban.clone(), cx))
            .unwrap();
        visual.run_until_parked();
        assert_eq!(opened.lock().unwrap().len(), 2, "a kanban note opens here");
        // The note is kept as it was, and no new monday note can be made.
        window
            .update(visual, |notes, _, _| {
                let saved = locked(&notes.store)
                    .unwrap()
                    .get_note(&monday)
                    .unwrap()
                    .unwrap();
                assert_eq!(MondayNote::parse(&saved.body).board, "9");
            })
            .unwrap();
        click(visual, "create-note-typed");
        assert!(visual.debug_bounds("note-type-kanban").is_some());
        assert!(visual.debug_bounds("note-type-monday").is_none());
    }

    fn hover(visual: &mut VisualTestContext, selector: &str) {
        let bounds = visual
            .debug_bounds(Box::leak(selector.to_owned().into_boxed_str()))
            .unwrap_or_else(|| panic!("{selector} is on screen"));
        visual.simulate_mouse_move(bounds.center(), None, Default::default());
        visual.run_until_parked();
    }

    fn seed_notes(
        cx: &mut TestAppContext,
        items: &[(&str, &str)],
    ) -> (gpui::WindowHandle<Notes>, VisualTestContext, Vec<String>) {
        cx.update(|cx| {
            input::bind(cx);
            crate::popover::bind(cx);
        });
        let window = open(cx);
        let mut visual = VisualTestContext::from_window(window.into(), cx);
        visual.simulate_resize(gpui::size(px(1200.), px(800.)));
        let ids = window
            .update(&mut visual, |notes, _, _| {
                let store = locked(&notes.store).unwrap();
                let mut ids = Vec::new();
                for (title, body) in items {
                    let note = store.create_note(Some("/work".into())).unwrap();
                    let mut upsert = note.upsert(true);
                    upsert.title = (*title).into();
                    upsert.body = (*body).into();
                    ids.push(store.upsert_note(&upsert).unwrap().id);
                }
                ids
            })
            .unwrap();
        window
            .update(&mut visual, |notes, _, cx| notes.refresh(cx))
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        (window, visual, ids)
    }

    #[gpui::test]
    fn deleting_an_unselected_note_from_its_row_keeps_selection_and_unsaved_edits(
        cx: &mut TestAppContext,
    ) {
        let (window, mut visual, ids) = seed_notes(
            cx,
            &[("First note", "Alpha body"), ("Scratch", "Throwaway")],
        );
        let visual = &mut visual;
        let (first, scratch) = (ids[0].clone(), ids[1].clone());
        window
            .update(visual, |notes, _, cx| {
                notes.select(first.clone(), cx);
                notes.body.update(cx, |input, cx| {
                    input.set_text("Unsaved body edit".into(), cx)
                });
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        assert!(
            visual
                .debug_bounds(Box::leak(
                    format!("note-row-delete-{scratch}").into_boxed_str()
                ))
                .is_none(),
            "row actions stay hidden until hovered"
        );
        hover(visual, &format!("saved-note-{scratch}"));
        click(visual, &format!("note-row-delete-{scratch}"));
        assert!(
            visual
                .debug_bounds(Box::leak(
                    format!("note-row-delete-yes-{scratch}").into_boxed_str()
                ))
                .is_some()
        );
        window
            .update(visual, |notes, _, _| {
                assert_eq!(notes.selected_note(), Some(first.as_str()));
            })
            .unwrap();
        click(visual, &format!("note-row-delete-yes-{scratch}"));
        window
            .update(visual, |notes, _, cx| {
                assert_eq!(notes.selected_note(), Some(first.as_str()));
                assert!(notes.dirty, "open note keeps its dirty state");
                assert!(notes.debounce.is_some(), "open note keeps pending debounce");
                assert_eq!(notes.body.read(cx).content.as_ref(), "Unsaved body edit");
                assert_eq!(notes.notes.len(), 1);
                assert!(
                    locked(&notes.store)
                        .unwrap()
                        .get_note(&scratch)
                        .unwrap()
                        .is_none()
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn deleting_the_selected_note_from_its_row_selects_first_shown(cx: &mut TestAppContext) {
        let (window, mut visual, ids) = seed_notes(cx, &[("One", "Body one"), ("Two", "Body two")]);
        let visual = &mut visual;
        let (one, two) = (ids[0].clone(), ids[1].clone());
        window
            .update(visual, |notes, _, cx| {
                notes.select(one.clone(), cx);
                notes
                    .body
                    .update(cx, |input, cx| input.set_text("Pending edit".into(), cx));
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        hover(visual, &format!("saved-note-{one}"));
        click(visual, &format!("note-row-delete-{one}"));
        click(visual, &format!("note-row-delete-yes-{one}"));
        visual.executor().advance_clock(Duration::from_millis(500));
        visual.run_until_parked();
        window
            .update(visual, |notes, _, cx| {
                assert_eq!(notes.selected_note(), Some(two.as_str()));
                assert_eq!(notes.body.read(cx).content.as_ref(), "Body two");
                assert!(!notes.dirty);
                assert!(notes.debounce.is_none());
                assert!(
                    locked(&notes.store)
                        .unwrap()
                        .get_note(&one)
                        .unwrap()
                        .is_none(),
                    "dropped pending save does not resurrect the deleted note"
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn keep_and_clicking_another_row_cancel_row_delete(cx: &mut TestAppContext) {
        let (window, mut visual, ids) =
            seed_notes(cx, &[("Keep me", "Body"), ("Other", "Other body")]);
        let visual = &mut visual;
        let (keep_me, other) = (ids[0].clone(), ids[1].clone());
        window
            .update(visual, |notes, _, cx| notes.select(other.clone(), cx))
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        hover(visual, &format!("saved-note-{keep_me}"));
        click(visual, &format!("note-row-delete-{keep_me}"));
        click(visual, &format!("note-row-delete-no-{keep_me}"));
        assert!(
            visual
                .debug_bounds(Box::leak(
                    format!("note-row-delete-yes-{keep_me}").into_boxed_str()
                ))
                .is_none()
        );
        window
            .update(visual, |notes, _, _| {
                assert_eq!(notes.selected_note(), Some(other.as_str()));
                assert!(
                    locked(&notes.store)
                        .unwrap()
                        .get_note(&keep_me)
                        .unwrap()
                        .is_some()
                );
            })
            .unwrap();
        // Clicking another row also cancels an open delete confirmation.
        hover(visual, &format!("saved-note-{keep_me}"));
        click(visual, &format!("note-row-delete-{keep_me}"));
        click(visual, &format!("saved-note-{other}"));
        assert!(
            visual
                .debug_bounds(Box::leak(
                    format!("note-row-delete-yes-{keep_me}").into_boxed_str()
                ))
                .is_none()
        );
    }

    #[gpui::test]
    fn clicking_row_delete_does_not_select_or_open_sprint_mode(cx: &mut TestAppContext) {
        let (window, mut visual, ids) = seed_notes(cx, &[("Regular", "Body")]);
        let visual = &mut visual;
        let regular = ids[0].clone();
        let opened = Arc::new(Mutex::new(Vec::<MondayNote>::new()));
        let entity = window.root(visual).unwrap();
        visual.update({
            let opened = opened.clone();
            move |_, cx| {
                cx.subscribe(&entity, move |_, event: &Event, _| {
                    if let Event::OpenSprintBoard(note) = event {
                        opened.lock().unwrap().push(note.clone());
                    }
                })
                .detach()
            }
        });
        let monday = window
            .update(visual, |notes, _, _| {
                let store = locked(&notes.store).unwrap();
                let note = store.create_note(Some("/work".into())).unwrap();
                store.set_note_language(&note.id, MONDAY).unwrap();
                let mut upsert = note.upsert(true);
                upsert.title = "Old Sprint".into();
                upsert.body =
                    r#"{"board":"9","boardName":"Sprint","groupBy":"status","mine":true}"#.into();
                store.upsert_note(&upsert).unwrap().id
            })
            .unwrap();
        window
            .update(visual, |notes, _, cx| {
                notes.reload_note(&monday, cx);
                notes.select(regular.clone(), cx);
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        hover(visual, &format!("saved-note-{monday}"));
        click(visual, &format!("note-row-delete-{monday}"));
        window
            .update(visual, |notes, _, _| {
                assert_eq!(notes.selected_note(), Some(regular.as_str()));
                assert!(opened.lock().unwrap().is_empty());
            })
            .unwrap();
        click(visual, &format!("note-row-delete-no-{monday}"));
        window
            .update(visual, |notes, _, _| {
                assert_eq!(notes.selected_note(), Some(regular.as_str()));
                assert!(opened.lock().unwrap().is_empty());
            })
            .unwrap();
    }

    #[gpui::test]
    fn renaming_an_unselected_note_saves_it_and_keeps_selection_and_unsaved_edits(
        cx: &mut TestAppContext,
    ) {
        let (window, mut visual, ids) = seed_notes(
            cx,
            &[
                ("Open note", "Initial body"),
                ("Meeting notes", "Agenda items"),
            ],
        );
        let visual = &mut visual;
        let (open_id, meeting_id) = (ids[0].clone(), ids[1].clone());
        window
            .update(visual, |notes, _, cx| {
                notes.select(open_id.clone(), cx);
                notes.body.update(cx, |input, cx| {
                    input.set_text("Unsaved body edit".into(), cx)
                });
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        assert!(
            visual
                .debug_bounds(Box::leak(
                    format!("note-row-rename-{meeting_id}").into_boxed_str()
                ))
                .is_none(),
            "rename button is hidden until hovered"
        );
        hover(visual, &format!("saved-note-{meeting_id}"));
        click(visual, &format!("note-row-rename-{meeting_id}"));
        window
            .update(visual, |notes, window, cx| {
                assert_eq!(notes.selected_note(), Some(open_id.as_str()));
                assert!(notes.rename.focus_handle(cx).is_focused(window));
                assert_eq!(
                    notes.rename.read(cx).selection_range(),
                    0.."Meeting notes".len(),
                    "all title text is selected on rename"
                );
            })
            .unwrap();
        visual.simulate_input("Q3 planning");
        visual.simulate_keystrokes("enter");
        visual.run_until_parked();
        window
            .update(visual, |notes, _, cx| {
                assert_eq!(notes.renaming, None);
                assert_eq!(notes.selected_note(), Some(open_id.as_str()));
                assert!(notes.dirty, "open note stays dirty");
                assert!(notes.debounce.is_some(), "open note keeps pending debounce");
                assert_eq!(notes.body.read(cx).content.as_ref(), "Unsaved body edit");
                let listed = notes
                    .notes
                    .iter()
                    .find(|note| note.id == meeting_id)
                    .unwrap();
                assert_eq!(listed.title, "Q3 planning");
                let stored = locked(&notes.store)
                    .unwrap()
                    .get_note(&meeting_id)
                    .unwrap()
                    .unwrap();
                assert_eq!(stored.title, "Q3 planning");
            })
            .unwrap();
    }

    #[gpui::test]
    fn renaming_the_selected_note_updates_detail_title_and_stored_title(cx: &mut TestAppContext) {
        let (window, mut visual, ids) =
            seed_notes(cx, &[("Old title", "Original body"), ("Other", "Other")]);
        let visual = &mut visual;
        let selected_id = ids[0].clone();
        window
            .update(visual, |notes, _, cx| {
                notes.select(selected_id.clone(), cx);
                notes.body.update(cx, |input, cx| {
                    input.set_text("Pending body edit".into(), cx)
                });
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        hover(visual, &format!("saved-note-{selected_id}"));
        click(visual, &format!("note-row-rename-{selected_id}"));
        visual.simulate_input("Updated title");
        visual.simulate_keystrokes("enter");
        visual.run_until_parked();
        window
            .update(visual, |notes, _, cx| {
                assert_eq!(notes.renaming, None);
                assert_eq!(notes.title.read(cx).content.as_ref(), "Updated title");
                let stored = locked(&notes.store)
                    .unwrap()
                    .get_note(&selected_id)
                    .unwrap()
                    .unwrap();
                assert_eq!(stored.title, "Updated title");
                assert_eq!(stored.body, "Pending body edit");
            })
            .unwrap();
    }

    #[gpui::test]
    fn empty_row_rename_keeps_old_title_and_blur_saves_rename(cx: &mut TestAppContext) {
        let (window, mut visual, ids) = seed_notes(cx, &[("Keep title", "Body")]);
        let visual = &mut visual;
        let id = ids[0].clone();
        hover(visual, &format!("saved-note-{id}"));
        click(visual, &format!("note-row-rename-{id}"));
        visual.simulate_input("   ");
        visual.simulate_keystrokes("enter");
        visual.run_until_parked();
        window
            .update(visual, |notes, _, _| {
                assert_eq!(notes.renaming, None);
                let stored = locked(&notes.store)
                    .unwrap()
                    .get_note(&id)
                    .unwrap()
                    .unwrap();
                assert_eq!(stored.title, "Keep title");
            })
            .unwrap();
        // Losing focus commits a non-empty rename.
        window
            .update(visual, |_, window, _| window.activate_window())
            .unwrap();
        visual.run_until_parked();
        hover(visual, &format!("saved-note-{id}"));
        click(visual, &format!("note-row-rename-{id}"));
        visual.refresh().unwrap();
        visual.simulate_input("Saved on blur");
        window
            .update(visual, |notes, window, cx| {
                window.focus(&notes.query.focus_handle(cx), cx);
            })
            .unwrap();
        visual.refresh().unwrap();
        visual.run_until_parked();
        window
            .update(visual, |notes, _, _| {
                assert_eq!(notes.renaming, None);
                let stored = locked(&notes.store)
                    .unwrap()
                    .get_note(&id)
                    .unwrap()
                    .unwrap();
                assert_eq!(stored.title, "Saved on blur");
            })
            .unwrap();
    }

    #[gpui::test]
    fn clicking_row_rename_does_not_select_and_switching_actions_saves_rename(
        cx: &mut TestAppContext,
    ) {
        let (window, mut visual, ids) =
            seed_notes(cx, &[("Regular", "Body"), ("Second", "Second body")]);
        let visual = &mut visual;
        let (regular, second) = (ids[0].clone(), ids[1].clone());
        let opened = Arc::new(Mutex::new(Vec::<MondayNote>::new()));
        let entity = window.root(visual).unwrap();
        visual.update({
            let opened = opened.clone();
            move |_, cx| {
                cx.subscribe(&entity, move |_, event: &Event, _| {
                    if let Event::OpenSprintBoard(note) = event {
                        opened.lock().unwrap().push(note.clone());
                    }
                })
                .detach()
            }
        });
        let monday = window
            .update(visual, |notes, _, _| {
                let store = locked(&notes.store).unwrap();
                let note = store.create_note(Some("/work".into())).unwrap();
                store.set_note_language(&note.id, MONDAY).unwrap();
                let mut upsert = note.upsert(true);
                upsert.title = "Old Sprint".into();
                upsert.body =
                    r#"{"board":"9","boardName":"Sprint","groupBy":"status","mine":true}"#.into();
                store.upsert_note(&upsert).unwrap().id
            })
            .unwrap();
        window
            .update(visual, |notes, _, cx| {
                notes.reload_note(&monday, cx);
                notes.select(regular.clone(), cx);
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        hover(visual, &format!("saved-note-{monday}"));
        click(visual, &format!("note-row-rename-{monday}"));
        window
            .update(visual, |notes, _, _| {
                assert_eq!(notes.selected_note(), Some(regular.as_str()));
                assert!(opened.lock().unwrap().is_empty());
                assert_eq!(notes.renaming.as_deref(), Some(monday.as_str()));
            })
            .unwrap();
        visual.simulate_input("Renamed Sprint");
        // Starting another rename saves the active one first.
        hover(visual, &format!("saved-note-{second}"));
        click(visual, &format!("note-row-rename-{second}"));
        window
            .update(visual, |notes, _, _| {
                assert_eq!(notes.selected_note(), Some(regular.as_str()));
                assert_eq!(notes.renaming.as_deref(), Some(second.as_str()));
                let stored = locked(&notes.store)
                    .unwrap()
                    .get_note(&monday)
                    .unwrap()
                    .unwrap();
                assert_eq!(stored.title, "Renamed Sprint");
            })
            .unwrap();
        visual.simulate_input("Second renamed");
        // Starting a delete confirmation also saves the active rename first.
        hover(visual, &format!("saved-note-{monday}"));
        click(visual, &format!("note-row-delete-{monday}"));
        window
            .update(visual, |notes, _, _| {
                assert_eq!(notes.renaming, None);
                assert_eq!(notes.confirm_delete.as_deref(), Some(monday.as_str()));
                let stored = locked(&notes.store)
                    .unwrap()
                    .get_note(&second)
                    .unwrap()
                    .unwrap();
                assert_eq!(stored.title, "Second renamed");
            })
            .unwrap();
    }

    #[gpui::test]
    fn escape_cancels_row_rename_and_delete_confirmation_before_closing(cx: &mut TestAppContext) {
        let (window, mut visual, ids) = seed_notes(
            cx,
            &[("Original title", "Body"), ("Second note", "More text")],
        );
        let visual = &mut visual;
        let id = ids[0].clone();
        let closed = Arc::new(Mutex::new(0usize));
        let entity = window.root(visual).unwrap();
        visual.update({
            let closed = closed.clone();
            move |_, cx| {
                cx.subscribe(&entity, move |_, event: &Event, _| {
                    if matches!(event, Event::Close) {
                        *closed.lock().unwrap() += 1;
                    }
                })
                .detach()
            }
        });
        window
            .update(visual, |notes, window, cx| {
                notes.list_width = 240.;
                window.activate_window();
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();

        // Escape during rename restores the old title even when on_blur is active.
        hover(visual, &format!("saved-note-{id}"));
        let row_bounds = visual
            .debug_bounds(Box::leak(format!("saved-note-{id}").into_boxed_str()))
            .unwrap();
        let rename_bounds = visual
            .debug_bounds(Box::leak(format!("note-row-rename-{id}").into_boxed_str()))
            .unwrap();
        let delete_bounds = visual
            .debug_bounds(Box::leak(format!("note-row-delete-{id}").into_boxed_str()))
            .unwrap();
        assert!(
            rename_bounds.left() >= row_bounds.left()
                && delete_bounds.right() <= row_bounds.right(),
            "hover buttons stay inside the row at the narrowest list width (240px)"
        );
        click(visual, &format!("note-row-rename-{id}"));
        visual.refresh().unwrap();
        visual.simulate_input("Aborted title");
        visual.simulate_keystrokes("escape");
        visual.refresh().unwrap();
        visual.run_until_parked();
        window
            .update(visual, |notes, _, _| {
                assert_eq!(notes.renaming, None);
                assert_eq!(*closed.lock().unwrap(), 0);
                let stored = locked(&notes.store)
                    .unwrap()
                    .get_note(&id)
                    .unwrap()
                    .unwrap();
                assert_eq!(stored.title, "Original title");
                let listed = notes.notes.iter().find(|note| note.id == id).unwrap();
                assert_eq!(listed.title, "Original title");
            })
            .unwrap();

        // Escape cancels delete confirmation before pickers or closing.
        hover(visual, &format!("saved-note-{id}"));
        click(visual, &format!("note-row-delete-{id}"));
        let yes_bounds = visual
            .debug_bounds(Box::leak(
                format!("note-row-delete-yes-{id}").into_boxed_str(),
            ))
            .unwrap();
        let no_bounds = visual
            .debug_bounds(Box::leak(
                format!("note-row-delete-no-{id}").into_boxed_str(),
            ))
            .unwrap();
        assert!(
            yes_bounds.left() >= row_bounds.left() && no_bounds.right() <= row_bounds.right(),
            "delete confirmation buttons stay inside the row at 240px width"
        );
        window
            .update(visual, |notes, _, _| {
                notes.picker = Some(Picker::New);
            })
            .unwrap();
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        window
            .update(visual, |notes, _, _| {
                assert_eq!(notes.confirm_delete, None);
                assert_eq!(
                    notes.picker,
                    Some(Picker::New),
                    "delete confirmation is dismissed before the picker"
                );
                assert_eq!(*closed.lock().unwrap(), 0);
                assert!(
                    locked(&notes.store)
                        .unwrap()
                        .get_note(&id)
                        .unwrap()
                        .is_some()
                );
            })
            .unwrap();
    }
}
