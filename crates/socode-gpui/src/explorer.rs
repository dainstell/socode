//! FileTree.tsx: the Explorer header, project root row and lazily listed
//! tree with Git colours, inline create/rename, clipboard, context menu,
//! dropped files and VS Code-style keyboard navigation. Directory reads and
//! every file operation run off the UI thread.
use crate::{
    file_icons::file_type_icon,
    git_status::{GitChanged, ProjectGit, status_color},
    input::{self, Input},
    popover::{Anchor, Menu, MenuAction, MenuEvent, MenuItem, menu_popover},
    project_search::{ProjectSearch, SearchEvent},
    right_panel::*,
    theme::*,
};
use gpui::{
    AnyElement, App, ClipboardEntry, ClipboardItem, Context, Entity, EventEmitter, ExternalPaths,
    FocusHandle, Focusable, FontWeight, KeyBinding, KeyDownEvent, ListAlignment, ListState,
    MouseButton, MouseDownEvent, Point, PromptLevel, Role, SharedString, Subscription, Window,
    actions, div, list, prelude::*, px, rgb,
};
use socode_core::{
    files::{self, DirEntry, NameIssueKind, Severity},
    scm,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Instant,
};

const MOD: &str = if cfg!(target_os = "macos") {
    "⌘"
} else {
    "Ctrl+"
};
const SHIFT: &str = if cfg!(target_os = "macos") {
    "⇧"
} else {
    "Shift+"
};
const REVEAL_LABEL: &str = if cfg!(target_os = "macos") {
    "Reveal in Finder"
} else if cfg!(target_os = "windows") {
    "Reveal in File Explorer"
} else {
    "Open Containing Folder"
};
const ROW: f32 = 30.;
const ENTRY_FONT_SIZE: f32 = 13.;

/// A reference to an existing file, distinct from files copied into the tree.
#[derive(Clone)]
pub(crate) struct DraggedFile(pub PathBuf);

impl Render for DraggedFile {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let name = self
            .0
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .px_2()
            .py_1p5()
            .rounded_md()
            .border_1()
            .border_color(stroke())
            .bg(pane_fill())
            .text_size(px(12.))
            .text_color(content(1.))
            .child(file_type_icon(&name, false, false, 16.))
            .child(div().max_w(px(240.)).truncate().child(name))
    }
}

actions!(
    explorer,
    [
        Down,
        Up,
        ExtendDown,
        ExtendUp,
        PageDown,
        PageUp,
        First,
        Last,
        Expand,
        Collapse,
        Activate,
        OpenSelected,
        Rename,
        Delete,
        ClearCut,
        CopyEntry,
        CutEntry,
        PasteEntry,
        CopyPath,
        CancelName
    ]
);

pub(crate) fn bind(cx: &mut App) {
    let m = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    let c = Some("Explorer");
    cx.bind_keys([
        KeyBinding::new("down", Down, c),
        KeyBinding::new("up", Up, c),
        KeyBinding::new("shift-down", ExtendDown, c),
        KeyBinding::new("shift-up", ExtendUp, c),
        KeyBinding::new("pagedown", PageDown, c),
        KeyBinding::new("pageup", PageUp, c),
        KeyBinding::new("home", First, c),
        KeyBinding::new("end", Last, c),
        KeyBinding::new("right", Expand, c),
        KeyBinding::new("left", Collapse, c),
        KeyBinding::new("enter", Activate, c),
        KeyBinding::new("cmd-down", OpenSelected, c),
        KeyBinding::new("f2", Rename, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("backspace", Delete, c),
        KeyBinding::new("escape", ClearCut, c),
        KeyBinding::new(&format!("{m}-c"), CopyEntry, c),
        KeyBinding::new(&format!("{m}-x"), CutEntry, c),
        KeyBinding::new(&format!("{m}-v"), PasteEntry, c),
        KeyBinding::new(&format!("{m}-shift-c"), CopyPath, c),
        KeyBinding::new("escape", CancelName, Some("ExplorerName")),
    ]);
}

#[derive(Clone, PartialEq)]
struct Clip {
    cut: bool,
    /// Each path with whether it is a folder; none lies inside another.
    items: Vec<(String, bool)>,
}
/// Whether `path` is `root` or lies inside it.
fn within(path: &str, root: &str) -> bool {
    path.strip_prefix(root)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}
/// Drops every path that lies inside another of the list, which an action
/// on its folder already covers.
fn top_level(mut rows: Vec<(String, bool)>) -> Vec<(String, bool)> {
    let all: Vec<String> = rows.iter().map(|(path, _)| path.clone()).collect();
    rows.retain(|(path, _)| !all.iter().any(|other| other != path && within(path, other)));
    rows
}
#[derive(Clone)]
struct Target {
    path: String,
    is_dir: bool,
    root: bool,
}
#[derive(Clone, PartialEq)]
enum NameMode {
    Create {
        id: u64,
        parent: String,
        is_dir: bool,
    },
    Rename {
        path: String,
        is_dir: bool,
    },
}
#[derive(Clone)]
enum Line {
    Note {
        depth: usize,
        text: String,
    },
    Entry {
        entry: DirEntry,
        depth: usize,
        open: bool,
    },
    Name {
        depth: usize,
        is_dir: bool,
    },
    Issue {
        depth: usize,
        text: Vec<(String, bool)>,
        error: bool,
    },
}
struct OpenMenu {
    target: Target,
    /// The rows Cut, Copy, Copy Path and Delete are for, as they were
    /// when the menu opened.
    rows: Vec<(String, bool)>,
    anchor: Point<gpui::Pixels>,
    menu: Entity<Menu>,
    _events: Subscription,
}
#[derive(Default, Clone)]
struct Saved {
    expanded: HashSet<String>,
    selected: Option<String>,
}

pub(crate) struct Explorer {
    git: Entity<ProjectGit>,
    cwd: String,
    enabled: bool,
    show_excluded: bool,
    /// Off for a tree of a folder that is no checkout (the scratch files):
    /// nothing of Git is offered.
    git_tools: bool,
    new_file_menu: bool,
    extra_items: Option<ExtraItems>,
    expanded: HashSet<String>,
    /// Expand All is still opening folders as their listings arrive.
    expanding_all: bool,
    selected: Option<String>,
    /// The rows selected together with a Cmd or Shift click, the selected
    /// one among them. Empty while a single row is selected.
    marked: HashSet<String>,
    /// Where a Shift click's range starts: the row last picked on its own.
    anchor: Option<String>,
    /// loadExpanded / loadSelected: remembered per project for the session.
    saved: HashMap<String, Saved>,
    /// listCachedDir: the last listing of each folder, or its error.
    dirs: HashMap<String, Result<Vec<DirEntry>, String>>,
    reading: HashSet<String>,
    naming: Option<NameMode>,
    name_input: Entity<Input>,
    name_attempted: bool,
    name_busy: bool,
    name_error: Option<String>,
    clip: Option<Clip>,
    menu: Option<OpenMenu>,
    search: Option<Entity<ProjectSearch>>,
    search_events: Option<Subscription>,
    drag_over: Option<String>,
    op_error: Option<String>,
    lines: Vec<Line>,
    list: ListState,
    /// The file in front in the editor, and whether the tree still has
    /// to open its folders and scroll to it.
    front: Option<String>,
    front_pending: bool,
    focus: FocusHandle,
    keyboard: bool,
    typeahead: (String, Option<Instant>),
    next_id: u64,
    /// Where the saved data sources are, to offer files to.
    pub(crate) database_dir: PathBuf,
    /// Paths of open editors with unsaved edits, skipped during Replace in Files.
    pub(crate) unsaved_paths: Option<crate::project_search::UnsavedPaths>,
    _subscriptions: Vec<Subscription>,
}

fn parent_of(path: &str) -> String {
    files::parent_path(path)
}
fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub(crate) struct OpenFile {
    pub path: String,
    /// A single click previews; a double click or Enter keeps it open.
    pub preview: bool,
}
impl EventEmitter<OpenFile> for Explorer {}
/// A file chosen from the menu to go to a data source's console.
pub(crate) struct SendFileToDatabase {
    pub path: String,
    pub source: String,
}
impl EventEmitter<SendFileToDatabase> for Explorer {}
/// A file's versions were asked for from the menu.
pub(crate) struct ShowFileHistory {
    pub cwd: String,
    pub path: String,
}
impl EventEmitter<ShowFileHistory> for Explorer {}
/// Shared file-action toast state. Name validation remains local to its field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileActionError(pub Option<String>);
impl EventEmitter<FileActionError> for Explorer {}
/// The header's eye was pressed: flip Settings > Show excluded files.
pub(crate) struct ToggleExcluded;
impl EventEmitter<ToggleExcluded> for Explorer {}
/// The header's New File was pressed in a tree whose owner makes new files
/// itself (`with_new_file_menu`), at this point.
pub(crate) struct NewFilePressed(pub Point<gpui::Pixels>);
impl EventEmitter<NewFilePressed> for Explorer {}
/// A row of the owner's own (`with_menu_items`) was picked for `path`.
pub(crate) struct ExtraAction {
    pub id: String,
    pub path: String,
}
impl EventEmitter<ExtraAction> for Explorer {}
/// The rows a tree's owner adds to the menu of the entry at a path (a
/// folder when the flag says so). Their ids start with `extra:`.
pub(crate) type ExtraItems = std::rc::Rc<dyn Fn(&str, bool, &App) -> Vec<MenuItem>>;
pub(crate) struct OpenSearchMatch {
    pub matched: socode_core::search::project::SearchMatch,
    pub pin: bool,
}
impl EventEmitter<OpenSearchMatch> for Explorer {}

impl Explorer {
    pub(crate) fn new(
        git: Entity<ProjectGit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name_input = cx.new(|cx| {
            let mut input = Input::field(
                "Type file name. Press Enter to confirm or Escape to cancel.",
                "",
                content(0.35),
                cx,
            );
            input.set_font_size(ENTRY_FONT_SIZE);
            input
        });
        let name_focus = name_input.read(cx).focus_handle(cx);
        let subscriptions = vec![
            cx.subscribe(&git, |this, _, _: &GitChanged, cx| this.git_changed(cx)),
            cx.observe(&git, |this, _, cx| {
                // Git colours follow every status read.
                if this.enabled {
                    cx.notify();
                }
                let _ = this;
            }),
            cx.subscribe_in(
                &name_input,
                window,
                |this, _, _: &input::Submitted, window, cx| this.finish_name(true, window, cx),
            ),
            cx.subscribe(&name_input, |this, _, _: &input::Changed, cx| {
                this.name_error = None;
                this.rebuild(cx);
            }),
            cx.on_blur(&name_focus, window, |this, window, cx| {
                if this.naming.is_some() && !this.name_busy {
                    let ok = this.issue(cx).is_none_or(|i| i.severity != Severity::Error);
                    this.finish_name(ok, window, cx);
                }
            }),
        ];
        Self {
            git,
            cwd: String::new(),
            enabled: false,
            show_excluded: true,
            git_tools: true,
            new_file_menu: false,
            extra_items: None,
            expanded: HashSet::new(),
            expanding_all: false,
            selected: None,
            saved: HashMap::new(),
            dirs: HashMap::new(),
            reading: HashSet::new(),
            naming: None,
            name_input,
            name_attempted: false,
            name_busy: false,
            name_error: None,
            marked: HashSet::new(),
            anchor: None,
            clip: None,
            menu: None,
            search: None,
            search_events: None,
            drag_over: None,
            op_error: None,
            lines: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(300.)),
            front: None,
            front_pending: false,
            focus: cx.focus_handle(),
            keyboard: false,
            typeahead: (String::new(), None),
            next_id: 0,
            database_dir: crate::data_dir().join("db"),
            unsaved_paths: None,
            _subscriptions: subscriptions,
        }
    }
    pub(crate) fn without_git_tools(mut self) -> Self {
        self.git_tools = false;
        self
    }
    pub(crate) fn with_new_file_menu(mut self) -> Self {
        self.new_file_menu = true;
        self
    }
    pub(crate) fn with_menu_items(mut self, items: ExtraItems) -> Self {
        self.extra_items = Some(items);
        self
    }
    pub(crate) fn set_show_excluded(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.show_excluded != show {
            self.show_excluded = show;
            self.rebuild(cx);
        }
    }
    pub(crate) fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let was = self.enabled;
        self.enabled = enabled;
        if enabled {
            self.sync_project(cx);
            if !was {
                self.refresh_loaded(cx);
            }
            self.show_front(cx);
        }
        if let Some(search) = &self.search {
            search.update(cx, |search, cx| search.set_active(enabled, cx));
        }
    }
    /// The tree follows the editor: the file in front has its folders
    /// opened and its row selected and scrolled to. A file that is already
    /// the one followed is left alone, so folders closed by hand stay closed.
    pub(crate) fn follow(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.front.as_deref() == Some(path) {
            return;
        }
        self.front = Some(path.to_owned());
        self.front_pending = true;
        if self.enabled {
            self.show_front(cx);
        }
    }
    /// The file the tree was last told is in front, for tests.
    #[cfg(test)]
    pub(crate) fn front(&self) -> Option<&str> {
        self.front.as_deref()
    }
    /// Asked for by name: shown again even when it is the file followed,
    /// since its folders may have been closed since.
    pub(crate) fn show(&mut self, path: &str, cx: &mut Context<Self>) {
        self.front = None;
        self.follow(path, cx);
    }
    fn show_front(&mut self, cx: &mut Context<Self>) {
        if !self.front_pending || !self.available() {
            return;
        }
        let Some(path) = self.front.clone() else {
            return;
        };
        // Another project's file, or the tree is still on the last project:
        // it is shown when the tree gets there.
        let Some(inside) = path
            .strip_prefix(&self.cwd)
            .and_then(|rest| rest.strip_prefix('/'))
        else {
            return;
        };
        let mut dirs = vec![self.cwd.clone()];
        let mut folder = self.cwd.clone();
        let parts: Vec<&str> = inside.split('/').collect();
        for part in &parts[..parts.len() - 1] {
            folder = format!("{folder}/{part}");
            dirs.push(folder.clone());
        }
        self.expand(&dirs, cx);
        self.pick(path);
        self.rebuild(cx);
    }
    /// Opens the search panel with `query` typed, from Search Everywhere.
    pub(crate) fn search_for(
        &mut self,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_search(window, cx);
        if let Some(search) = &self.search {
            search.update(cx, |search, cx| search.set_query(query, cx));
        }
    }
    pub(crate) fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_project(cx);
        self.menu = None;
        if let Some(search) = &self.search {
            search.update(cx, |search, cx| search.focus(window, cx));
            return;
        }
        let unsaved = self.unsaved_paths.clone();
        let search = cx.new(|cx| {
            ProjectSearch::new(self.cwd.clone(), self.enabled, cx).with_unsaved_paths(unsaved)
        });
        self.search_events = Some(cx.subscribe_in(
            &search,
            window,
            |this, _, event: &SearchEvent, window, cx| match event {
                SearchEvent::Close => {
                    this.close_search(window, cx);
                }
                SearchEvent::Open { matched, pin, .. } => cx.emit(OpenSearchMatch {
                    matched: matched.clone(),
                    pin: *pin,
                }),
            },
        ));
        search.update(cx, |search, cx| search.focus(window, cx));
        self.search = Some(search);
        cx.notify();
    }
    /// Opens the search panel in Content mode with the Replace row shown.
    pub(crate) fn open_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_search(window, cx);
        if let Some(search) = &self.search {
            search.update(cx, |search, cx| search.open_replace(window, cx));
        }
    }
    /// Escape also reaches this from the editor after opening a search result.
    pub(crate) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(search) = &self.search else {
            return false;
        };
        if search.read(cx).is_composing(cx) {
            return true;
        }
        self.search = None;
        self.search_events = None;
        window.focus(&self.focus, cx);
        cx.notify();
        true
    }
    /// notifyDirsChanged on window focus.
    pub(crate) fn resume(&mut self, cx: &mut Context<Self>) {
        if self.enabled {
            self.refresh_loaded(cx);
        }
    }
    fn git_changed(&mut self, cx: &mut Context<Self>) {
        if self.enabled {
            if !self.sync_project(cx) {
                self.refresh_loaded(cx);
            }
        } else if self.git.read(cx).root != self.cwd {
            // Keep the hidden tree intact; rebuild it when Files is shown.
        }
    }
    fn sync_project(&mut self, cx: &mut Context<Self>) -> bool {
        let root = self.git.read(cx).root.clone();
        if root == self.cwd {
            return false;
        }
        if !self.cwd.is_empty() {
            self.saved.insert(
                self.cwd.clone(),
                Saved {
                    expanded: std::mem::take(&mut self.expanded),
                    selected: self.selected.take(),
                },
            );
        }
        self.cwd = root.clone();
        if let Some(search) = &self.search {
            search.update(cx, |search, cx| search.set_root(root.clone(), cx));
        }
        let saved = self.saved.get(&root).cloned().unwrap_or_else(|| Saved {
            expanded: HashSet::from([root.clone()]),
            selected: None,
        });
        self.expanded = saved.expanded;
        self.expanding_all = false;
        self.selected = saved.selected;
        self.marked.clear();
        self.anchor = None;
        self.naming = None;
        self.clip = None;
        self.menu = None;
        self.set_operation_error(None, cx);
        self.list.scroll_to(gpui::ListOffset::default());
        self.read_dir(root, cx);
        self.rebuild(cx);
        // The file in front may be this project's.
        self.front_pending = self.front.is_some();
        self.show_front(cx);
        true
    }
    fn available(&self) -> bool {
        !self.cwd.is_empty() && self.cwd != "~"
    }
    fn read_dir(&mut self, path: String, cx: &mut Context<Self>) {
        if !self.reading.insert(path.clone()) {
            return;
        }
        let dir = PathBuf::from(&path);
        let work = cx
            .background_executor()
            .spawn(async move { files::list_dir(&dir) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.reading.remove(&path);
                if this.dirs.get(&path) != Some(&result) {
                    this.dirs.insert(path.clone(), result);
                    if this.expanding_all && this.expanded.contains(&path) {
                        this.expand_below(vec![path], cx);
                    }
                    this.rebuild(cx);
                }
            });
        })
        .detach();
    }
    /// Rereads every folder shown, keeping the current rows meanwhile.
    fn refresh_loaded(&mut self, cx: &mut Context<Self>) {
        let mut shown: Vec<String> = self
            .expanded
            .iter()
            .filter(|p| *p == &self.cwd || self.dirs.contains_key(&parent_of(p)))
            .cloned()
            .collect();
        if !shown.contains(&self.cwd) {
            shown.push(self.cwd.clone());
        }
        for path in shown {
            self.read_dir(path, cx);
        }
    }
    fn forget(&mut self, path: &str) {
        let prefix = format!("{path}/");
        self.dirs
            .retain(|k, _| k != path && !k.starts_with(&prefix));
    }
    fn is_dir_at(&self, path: &str) -> bool {
        if path == self.cwd {
            return true;
        }
        match self.dirs.get(&parent_of(path)) {
            Some(Ok(entries)) => entries
                .iter()
                .find(|e| e.path == path)
                .map(|e| e.is_dir)
                .unwrap_or_else(|| self.dirs.contains_key(path)),
            _ => self.dirs.contains_key(path),
        }
    }
    fn create_parent(&self, at: Option<&str>) -> String {
        files::create_parent_of(&self.cwd, at, |p| self.is_dir_at(p))
    }
    fn siblings(&self, parent: &str, except: Option<&str>) -> Vec<String> {
        match self.dirs.get(parent) {
            Some(Ok(entries)) => entries
                .iter()
                .map(|e| e.name.clone())
                .filter(|n| Some(n.as_str()) != except)
                .collect(),
            _ => Vec::new(),
        }
    }
    fn issue(&self, cx: &App) -> Option<files::NameIssue> {
        let value = self.name_input.read(cx).content.to_string();
        let siblings = match self.naming.as_ref()? {
            NameMode::Create { parent, .. } => self.siblings(parent, None),
            NameMode::Rename { path, .. } => self.siblings(&parent_of(path), Some(basename(path))),
        };
        files::validate_file_name(&value, &siblings)
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let mut lines = Vec::new();
        if self.available() && self.expanded.contains(&self.cwd) {
            self.push_children(&self.cwd.clone(), 0, &mut lines, cx);
        }
        let old = self.lines.len();
        self.lines = lines;
        // Splicing every row moves the list's scroll top to row 0, so a
        // rebuild (a right click, a folder read) would jump to the top.
        let scroll_top = self.list.logical_scroll_top();
        self.list.splice(0..old, self.lines.len());
        self.list.scroll_to(scroll_top);
        // Folders are read in the background: the followed file's row is
        // scrolled to in the rebuild that first has it.
        if self.front_pending
            && let Some(front) = &self.front
            && let Some(ix) = (self.lines.iter())
                .position(|l| matches!(l, Line::Entry { entry, .. } if entry.path == *front))
        {
            self.front_pending = false;
            self.list.scroll_to_reveal_item(ix);
        }
        cx.notify();
    }
    fn push_children(&self, parent: &str, depth: usize, lines: &mut Vec<Line>, cx: &App) {
        let listing = self.dirs.get(parent);
        let creating = match &self.naming {
            Some(NameMode::Create {
                parent: p, is_dir, ..
            }) if p == parent => Some(*is_dir),
            _ => None,
        };
        if let Some(Err(error)) = listing {
            lines.push(Line::Note {
                depth,
                text: error.clone(),
            });
        }
        if creating == Some(true) {
            self.push_name(depth, true, lines, cx);
        }
        if listing.is_none() {
            lines.push(Line::Note {
                depth,
                text: "…".into(),
            });
        }
        let entries: Vec<&DirEntry> = match listing {
            Some(Ok(entries)) => entries
                .iter()
                .filter(|e| self.show_excluded || !e.ignored)
                .collect(),
            _ => Vec::new(),
        };
        for entry in entries.iter().filter(|e| e.is_dir) {
            self.push_entry(entry, depth, lines, cx);
        }
        if creating == Some(false) {
            self.push_name(depth, false, lines, cx);
        }
        for entry in entries.iter().filter(|e| !e.is_dir) {
            self.push_entry(entry, depth, lines, cx);
        }
    }
    fn push_entry(&self, entry: &DirEntry, depth: usize, lines: &mut Vec<Line>, cx: &App) {
        let open = entry.is_dir && self.expanded.contains(&entry.path);
        if matches!(&self.naming, Some(NameMode::Rename { path, .. }) if path == &entry.path) {
            self.push_name(depth, entry.is_dir, lines, cx);
        } else {
            lines.push(Line::Entry {
                entry: entry.clone(),
                depth,
                open,
            });
        }
        if open {
            self.push_children(&entry.path, depth + 1, lines, cx);
        }
    }
    /// NameRow and its NameIssueView.
    fn push_name(&self, depth: usize, is_dir: bool, lines: &mut Vec<Line>, cx: &App) {
        lines.push(Line::Name { depth, is_dir });
        let value = self.name_input.read(cx).content.to_string();
        let issue = self.issue(cx);
        let show = self.name_error.is_some()
            || issue.as_ref().is_some_and(|i| {
                i.severity == Severity::Warning
                    || (i.kind != NameIssueKind::Empty && !value.is_empty())
                    || (i.kind == NameIssueKind::Empty && self.name_attempted)
            });
        if !show {
            return;
        }
        let text: Vec<(String, bool)> = if let Some(error) = &self.name_error {
            vec![(error.clone(), false)]
        } else if let Some(issue) = &issue {
            match issue.kind {
                NameIssueKind::Empty => {
                    vec![("A file or folder name must be provided.".into(), false)]
                }
                NameIssueKind::Slash => {
                    vec![(
                        "A file or folder name cannot start with a slash.".into(),
                        false,
                    )]
                }
                NameIssueKind::Exists => vec![
                    ("A file or folder ".into(), false),
                    (issue.name.clone(), true),
                    (
                        " already exists at this location. Please choose a different name.".into(),
                        false,
                    ),
                ],
                NameIssueKind::Invalid => vec![
                    ("The name ".into(), false),
                    (issue.name.clone(), true),
                    (
                        " is not valid as a file or folder name. Please choose a different name."
                            .into(),
                        false,
                    ),
                ],
                NameIssueKind::Whitespace => vec![(
                    "Leading or trailing whitespace detected in file or folder name.".into(),
                    false,
                )],
            }
        } else {
            return;
        };
        let error = self.name_error.is_some()
            || issue.as_ref().is_none_or(|i| i.severity == Severity::Error);
        lines.push(Line::Issue { depth, text, error });
    }

    fn select(&mut self, path: String, cx: &mut Context<Self>) {
        self.selected = Some(path);
        cx.notify();
    }
    /// Selects `path` alone, ending a selection of several rows.
    fn pick(&mut self, path: String) {
        self.marked.clear();
        self.anchor = Some(path.clone());
        self.selected = Some(path);
    }
    /// The rows an action applies to: the rows selected together that are
    /// still shown, in the tree's order, or else the selected row.
    fn chosen(&self) -> Vec<(String, bool)> {
        let mut rows = self.nav_rows();
        rows.retain(|(path, _)| *path != self.cwd && self.marked.contains(path));
        if rows.is_empty() {
            rows.push(self.current());
        }
        rows
    }
    /// A Cmd click: adds the row to the selection or takes it out.
    fn toggle_mark(&mut self, path: String, cx: &mut Context<Self>) {
        if self.marked.is_empty()
            && let Some(selected) = self.selected.clone()
            && selected != self.cwd
        {
            self.marked.insert(selected);
        }
        if self.marked.remove(&path) {
            if self.selected.as_deref() == Some(path.as_str()) {
                self.selected = (self.nav_rows().into_iter())
                    .map(|(row, _)| row)
                    .find(|row| self.marked.contains(row));
            }
        } else {
            self.marked.insert(path.clone());
            self.selected = Some(path.clone());
        }
        self.anchor = Some(path);
        cx.notify();
    }
    /// A Shift click: selects every row from the anchor to `path`.
    fn mark_to(&mut self, path: String, cx: &mut Context<Self>) {
        let rows: Vec<String> = (self.nav_rows().into_iter())
            .map(|(row, _)| row)
            .filter(|row| *row != self.cwd)
            .collect();
        let at = |path: &str| rows.iter().position(|row| row == path);
        let anchor = (self.anchor.clone())
            .or_else(|| self.selected.clone())
            .filter(|anchor| at(anchor).is_some())
            .unwrap_or_else(|| path.clone());
        let (Some(from), Some(to)) = (at(&anchor), at(&path)) else {
            return;
        };
        self.marked = rows[from.min(to)..=from.max(to)].iter().cloned().collect();
        self.anchor = Some(anchor);
        self.select(path, cx);
    }
    /// Copy or Cut: remembers the rows for the next Paste.
    fn hold(&mut self, cut: bool, rows: Vec<(String, bool)>, cx: &mut Context<Self>) {
        let mut items = top_level(rows);
        items.retain(|(path, _)| *path != self.cwd);
        if items.is_empty() {
            return;
        }
        self.clip = Some(Clip { cut, items });
        self.rebuild(cx);
    }
    fn toggle(&mut self, path: &str, cx: &mut Context<Self>) {
        self.expanding_all = false;
        if !self.expanded.remove(path) {
            self.expanded.insert(path.to_owned());
            if !self.dirs.contains_key(path) {
                self.read_dir(path.to_owned(), cx);
            }
        }
        self.rebuild(cx);
    }
    fn expand(&mut self, dirs: &[String], cx: &mut Context<Self>) {
        for dir in dirs {
            if self.expanded.insert(dir.clone()) && !self.dirs.contains_key(dir) {
                self.read_dir(dir.clone(), cx);
            }
        }
    }
    fn collapse_all(&mut self, cx: &mut Context<Self>) {
        self.naming = None;
        self.expanding_all = false;
        self.expanded = HashSet::from([self.cwd.clone()]);
        self.rebuild(cx);
    }
    /// No folder below the root is open.
    fn all_collapsed(&self) -> bool {
        self.expanded.iter().all(|path| *path == self.cwd)
    }
    /// The header's fold button: opens every folder when none is open,
    /// else closes them all.
    fn toggle_all(&mut self, cx: &mut Context<Self>) {
        if self.all_collapsed() {
            self.naming = None;
            self.expanding_all = true;
            self.expanded.insert(self.cwd.clone());
            self.expand_below(vec![self.cwd.clone()], cx);
            self.rebuild(cx);
        } else {
            self.collapse_all(cx);
        }
    }
    /// Opens the folders below `folders` as far as their listings are known
    /// and asks for the rest, which go on from `read_dir` when they arrive.
    /// Ignored folders (dependencies, build output, `.git`) stay closed.
    fn expand_below(&mut self, mut folders: Vec<String>, cx: &mut Context<Self>) {
        // A link to a folder above itself would never end.
        const MAX_DEPTH: usize = 32;
        while let Some(folder) = folders.pop() {
            let Some(listing) = self.dirs.get(&folder) else {
                self.read_dir(folder, cx);
                continue;
            };
            let below = self.cwd.len().min(folder.len());
            if folder[below..].matches('/').count() >= MAX_DEPTH {
                continue;
            }
            let children: Vec<String> = (listing.iter().flatten())
                .filter(|entry| entry.is_dir && !entry.ignored)
                .map(|entry| entry.path.clone())
                .collect();
            for child in children {
                if self.expanded.insert(child.clone()) {
                    folders.push(child);
                }
            }
        }
    }

    fn start_create(
        &mut self,
        is_dir: bool,
        at: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let parent = self.create_parent(at.as_deref().or(self.selected.as_deref()));
        self.next_id += 1;
        self.expand(&[self.cwd.clone(), parent.clone()], cx);
        self.begin_name(
            NameMode::Create {
                id: self.next_id,
                parent,
                is_dir,
            },
            String::new(),
            window,
            cx,
        );
    }
    fn start_rename(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if path == self.cwd {
            return;
        }
        self.menu = None;
        let is_dir = self.is_dir_at(&path);
        let name = basename(&path).to_owned();
        self.pick(path.clone());
        self.begin_name(NameMode::Rename { path, is_dir }, name.clone(), window, cx);
        // Files select their stem, folders the whole name.
        let end = if is_dir {
            name.len()
        } else {
            name.rfind('.').filter(|&d| d > 0).unwrap_or(name.len())
        };
        self.name_input
            .update(cx, |i, cx| i.select_range(0..end, cx));
    }
    fn begin_name(
        &mut self,
        mode: NameMode,
        initial: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.naming = Some(mode);
        self.name_attempted = false;
        self.name_busy = false;
        self.name_error = None;
        self.name_input.update(cx, |i, cx| i.set_text(initial, cx));
        let focus = self.name_input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.rebuild(cx);
        if let Some(ix) = self
            .lines
            .iter()
            .position(|l| matches!(l, Line::Name { .. }))
        {
            self.list.scroll_to_reveal_item(ix);
        }
    }
    fn cancel_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.naming = None;
        window.focus(&self.focus, cx);
        self.rebuild(cx);
    }
    fn finish_name(&mut self, commit: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mode) = self.naming.clone() else {
            return;
        };
        if self.name_busy {
            return;
        }
        if !commit {
            self.cancel_name(window, cx);
            return;
        }
        if self
            .issue(cx)
            .is_some_and(|i| i.severity == Severity::Error)
        {
            self.name_attempted = true;
            self.rebuild(cx);
            return;
        }
        let raw = self.name_input.read(cx).content.to_string();
        let name = files::well_formed_file_name(&raw);
        let cwd = self.cwd.clone();
        match mode {
            NameMode::Rename { path, is_dir } => {
                if name.is_empty() || (name == basename(&path) && !raw.contains(['/', '\\'])) {
                    self.cancel_name(window, cx);
                    return;
                }
                self.name_busy = true;
                let from = path.clone();
                let work = cx.background_executor().spawn({
                    let name = name.clone();
                    async move { files::rename_path(Path::new(&from), &name) }
                });
                cx.spawn_in(window, async move |this, cx| {
                    let result = work.await;
                    let _ = this.update_in(cx, |this, window, cx| match result {
                        Ok(next) => {
                            let parent = parent_of(&path);
                            if is_dir {
                                this.forget(&path);
                            }
                            let touched = files::dirs_touched_by_create(&parent, &name);
                            for dir in touched.iter().chain([&parent]) {
                                this.read_dir(dir.clone(), cx);
                            }
                            this.naming = None;
                            this.expand(&touched, cx);
                            this.remap(&path, &next);
                            this.after_op(window, cx);
                        }
                        Err(error) => this.name_failed(error, cx),
                    });
                })
                .detach();
            }
            NameMode::Create { id, parent, is_dir } => {
                let as_folder = is_dir || raw.ends_with(['/', '\\']);
                self.name_busy = true;
                let at = parent.clone();
                let work = cx.background_executor().spawn({
                    let name = name.clone();
                    async move { files::create_path(Path::new(&at), &name, as_folder) }
                });
                cx.spawn_in(window, async move |this, cx| {
                    let result = work.await;
                    let _ = this.update_in(cx, |this, window, cx| match result {
                        Ok(created) => {
                            let touched = files::dirs_touched_by_create(&parent, &name);
                            for dir in &touched {
                                this.read_dir(dir.clone(), cx);
                            }
                            if matches!(&this.naming, Some(NameMode::Create { id: i, .. }) if *i == id) {
                                this.naming = None;
                            }
                            this.expand(&touched, cx);
                            this.pick(created.clone());
                            let _ = cwd;
                            this.after_op(window, cx);
                            // A new file is there to be written: it opens
                            // and takes the keyboard.
                            if !as_folder {
                                cx.emit(OpenFile {
                                    path: created,
                                    preview: false,
                                });
                            }
                        }
                        Err(error) => this.name_failed(error, cx),
                    });
                })
                .detach();
            }
        }
    }
    fn name_failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.name_busy = false;
        self.name_error = Some(error);
        self.rebuild(cx);
    }
    fn after_op(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.name_busy = false;
        window.focus(&self.focus, cx);
        self.git.update(cx, |git, cx| git.changed(cx));
        self.rebuild(cx);
    }
    fn remap(&mut self, from: &str, to: &str) {
        self.expanded = self
            .expanded
            .iter()
            .map(|p| files::rebase_path(p, from, to))
            .collect();
        if let Some(selected) = &self.selected {
            self.selected = Some(files::rebase_path(selected, from, to));
        }
        self.marked = (self.marked.iter())
            .map(|p| files::rebase_path(p, from, to))
            .collect();
        if let Some(anchor) = &self.anchor {
            self.anchor = Some(files::rebase_path(anchor, from, to));
        }
        if let Some(clip) = &mut self.clip {
            for (path, _) in &mut clip.items {
                if within(path, from) {
                    *path = files::rebase_path(path, from, to);
                }
            }
        }
    }
    fn set_operation_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.op_error = error.clone();
        cx.emit(FileActionError(error));
    }
    fn fail(&mut self, error: String, cx: &mut Context<Self>) {
        self.set_operation_error(Some(error), cx);
        self.rebuild(cx);
    }
    /// `run`: operation errors route to the shared toast until the next action.
    fn run(
        &mut self,
        work: impl FnOnce() -> Result<Option<String>, String> + Send + 'static,
        touched: Vec<String>,
        forget: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_operation_error(None, cx);
        let task = cx.background_executor().spawn(async move { work() });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(created) => {
                    for path in &forget {
                        this.forget(path);
                    }
                    for dir in &touched {
                        this.read_dir(dir.clone(), cx);
                    }
                    this.expand(&touched, cx);
                    if let Some(created) = created {
                        this.pick(created);
                    }
                    this.after_op(window, cx);
                }
                Err(error) => this.fail(error, cx),
            });
        })
        .detach();
    }
    fn delete(&mut self, rows: Vec<(String, bool)>, window: &mut Window, cx: &mut Context<Self>) {
        let mut rows = top_level(rows);
        rows.retain(|(path, _)| *path != self.cwd);
        let (message, detail) = match rows.as_slice() {
            [] => return,
            [(path, true)] => (
                format!(
                    "Delete folder “{}” and everything inside it?",
                    basename(path)
                ),
                None,
            ),
            [(path, false)] => (format!("Delete “{}”?", basename(path)), None),
            _ => (
                format!("Delete {} items?", rows.len()),
                (rows.iter().any(|(_, is_dir)| *is_dir))
                    .then_some("Folders are deleted with everything inside them."),
            ),
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            &message,
            detail,
            &["OK", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if !matches!(answer.await, Ok(0)) {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                let gone = |path: &str| rows.iter().find(|(row, _)| within(path, row));
                if let Some((row, _)) = this.selected.as_deref().and_then(gone) {
                    this.selected = Some(parent_of(row));
                }
                this.marked.clear();
                this.anchor = None;
                if let Some(clip) = &mut this.clip {
                    clip.items.retain(|(path, _)| gone(path).is_none());
                    if clip.items.is_empty() {
                        this.clip = None;
                    }
                }
                let mut parents: Vec<String> = Vec::new();
                for (path, _) in &rows {
                    let parent = parent_of(path);
                    if !parents.contains(&parent) {
                        parents.push(parent);
                    }
                }
                let folders = (rows.iter())
                    .filter(|(_, is_dir)| *is_dir)
                    .map(|(path, _)| path.clone())
                    .collect();
                this.run(
                    move || {
                        for (path, _) in &rows {
                            files::delete_path(Path::new(path))?;
                        }
                        Ok(None)
                    },
                    parents,
                    folders,
                    window,
                    cx,
                );
            });
        })
        .detach();
    }
    fn paste(&mut self, at: String, window: &mut Window, cx: &mut Context<Self>) {
        let dest = self.create_parent(Some(&at));
        let Some(clip) = self.clip.clone() else {
            // clipboardFilePaths: files copied in Finder.
            let paths: Vec<PathBuf> = cx
                .read_from_clipboard()
                .map(|item| {
                    item.entries()
                        .iter()
                        .filter_map(|e| match e {
                            ClipboardEntry::ExternalPaths(p) => Some(p.paths().to_vec()),
                            _ => None,
                        })
                        .flatten()
                        .collect()
                })
                .unwrap_or_default();
            self.copy_external(paths, dest, window, cx);
            return;
        };
        if (clip.items.iter()).any(|(path, is_dir)| *is_dir && within(&dest, path)) {
            self.fail("Cannot paste a folder into itself.".into(), cx);
            return;
        }
        if clip.cut {
            let to_parent = dest.clone();
            let task = cx.background_executor().spawn(async move {
                // What was moved before one fails has still moved.
                let mut moved = Vec::new();
                for (from, is_dir) in clip.items {
                    match files::move_path(Path::new(&from), Path::new(&to_parent)) {
                        Ok(created) => moved.push((from, is_dir, created)),
                        Err(error) => return (moved, Some(error)),
                    }
                }
                (moved, None)
            });
            cx.spawn_in(window, async move |this, cx| {
                let (moved, error) = task.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if moved.is_empty()
                        && let Some(error) = error
                    {
                        // Nothing moved: what was cut is still cut.
                        return this.fail(error, cx);
                    }
                    for (from, is_dir, created) in &moved {
                        if *is_dir {
                            this.forget(from);
                        }
                        for dir in files::dirs_touched_by_move(from, created) {
                            this.read_dir(dir, cx);
                        }
                        this.remap(from, created);
                    }
                    this.clip = None;
                    this.expand(std::slice::from_ref(&dest), cx);
                    if let Some((_, _, created)) = moved.last() {
                        this.pick(created.clone());
                    }
                    this.after_op(window, cx);
                    if let Some(error) = error {
                        this.fail(error, cx);
                    }
                });
            })
            .detach();
        } else {
            let to = dest.clone();
            self.run(
                move || {
                    let mut created = None;
                    for (from, _) in &clip.items {
                        created = Some(files::copy_path(Path::new(from), Path::new(&to))?);
                    }
                    Ok(created)
                },
                vec![dest],
                Vec::new(),
                window,
                cx,
            );
        }
    }
    fn copy_external(
        &mut self,
        paths: Vec<PathBuf>,
        dest: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let to = dest.clone();
        self.run(
            move || {
                let mut created = None;
                for from in &paths {
                    created = Some(files::copy_path(from, Path::new(&to))?);
                }
                Ok(created)
            },
            vec![dest],
            Vec::new(),
            window,
            cx,
        );
    }
    fn duplicate(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if path == self.cwd {
            return;
        }
        let parent = parent_of(&path);
        let to = parent.clone();
        self.run(
            move || files::copy_path(Path::new(&path), Path::new(&to)).map(Some),
            vec![parent],
            Vec::new(),
            window,
            cx,
        );
    }
    fn reveal(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.run(
            move || files::reveal_path(Path::new(&path)).map(|_| None),
            Vec::new(),
            Vec::new(),
            window,
            cx,
        );
    }

    /// Git does not track this file yet, or something in this folder.
    fn has_untracked(&self, target: &Target, cx: &App) -> bool {
        let git = self.git.read(cx);
        if !target.is_dir {
            return git.statuses.files.get(&target.path).map(String::as_str) == Some("untracked");
        }
        let inside = format!("{}/", target.path);
        git.index.as_ref().is_some_and(|index| {
            index
                .files
                .iter()
                .any(|file| file.status == "untracked" && file.path.starts_with(&inside))
        })
    }
    /// Hides the file, or the folder with everything in it, from Git in this
    /// clone only (`.git/info/exclude`, never committed).
    fn ignore_locally(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        let Some(relative) = target
            .path
            .strip_prefix(&self.cwd)
            .map(|rest| rest.trim_start_matches('/'))
            .filter(|rest| !rest.is_empty())
        else {
            return;
        };
        let relative = format!("{relative}{}", if target.is_dir { "/" } else { "" });
        let cwd = self.cwd.clone();
        self.run(
            move || scm::ignore_locally(Path::new(&cwd), &[relative]).map(|_| None),
            Vec::new(),
            Vec::new(),
            window,
            cx,
        );
    }

    fn open_menu(
        &mut self,
        target: Target,
        at: Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.naming = None;
        // A right click on one of several selected rows is for all of them.
        if self.marked.contains(&target.path) {
            self.selected = Some(target.path.clone());
        } else {
            self.pick(target.path.clone());
        }
        let many = self.marked.len() > 1;
        let paste_parent = if target.is_dir {
            target.path.clone()
        } else {
            parent_of(&target.path)
        };
        let paste_blocked = self.clip.as_ref().is_some_and(|c| {
            (c.items.iter()).any(|(path, is_dir)| *is_dir && within(&paste_parent, path))
        });
        let root = target.root;
        let ignorable = self.git_tools && !root && self.has_untracked(&target, cx);
        let sources = if target.is_dir {
            Vec::new()
        } else {
            crate::database::send_targets(&self.database_dir, &self.cwd)
        };
        let mut items: Vec<MenuItem> = vec![
            MenuAction::new("new-file", "New File").into(),
            MenuAction::new("new-folder", "New Folder").into(),
            MenuItem::Separator,
            MenuAction::new("cut", "Cut")
                .shortcut(format!("{MOD}X"))
                .disabled(root)
                .into(),
            MenuAction::new("copy", "Copy")
                .shortcut(format!("{MOD}C"))
                .disabled(root)
                .into(),
            MenuAction::new("paste", "Paste")
                .shortcut(format!("{MOD}V"))
                .disabled(paste_blocked)
                .into(),
            MenuAction::new("duplicate", "Duplicate")
                .disabled(root || many)
                .into(),
            MenuItem::Separator,
            MenuAction::new("copy-path", "Copy Path")
                .shortcut(format!("{MOD}{SHIFT}C"))
                .into(),
            MenuAction::new("copy-relative-path", "Copy Relative Path").into(),
            MenuItem::Separator,
            MenuAction::new("rename", "Rename")
                .shortcut("F2")
                .disabled(root || many)
                .into(),
            MenuAction::new("delete", "Delete")
                .shortcut("⌫")
                .disabled(root)
                .danger()
                .into(),
            MenuItem::Separator,
        ];
        if self.git_tools {
            items.push(
                MenuAction::new("git-history", "Git History")
                    .disabled(target.is_dir)
                    .into(),
            );
        }
        items.push(MenuAction::new("reveal", REVEAL_LABEL).into());
        if ignorable {
            // After Git History.
            let at = items.len() - 1;
            items.insert(
                at,
                MenuAction::new("git-ignore", "Ignore Locally (.git/info/exclude)").into(),
            );
        }
        if !sources.is_empty() {
            items.extend([
                MenuItem::Separator,
                MenuAction::new("send-database", "Send to Database")
                    .icon("database")
                    .submenu(
                        sources
                            .iter()
                            .enumerate()
                            .map(|(ix, source)| {
                                MenuAction::new(
                                    format!("send-db:{}", source.id),
                                    source.name.clone(),
                                )
                                .checked(ix == 0)
                            })
                            .collect(),
                    )
                    .into(),
            ]);
        }
        items.extend(crate::plugin_buttons::menu_items(
            &crate::plugin_buttons::buttons(
                crate::plugin_buttons::Place::FilesContext,
                Some(&target.path),
                target.is_dir,
                cx,
            ),
        ));
        if let Some(extra) = &self.extra_items {
            let more = extra(&target.path, target.is_dir, cx);
            if !more.is_empty() {
                items.push(MenuItem::Separator);
                items.extend(more);
            }
        }
        self.menu = None;
        let menu = cx.new(|cx| Menu::new("File actions", items, window, cx));
        let events = cx.subscribe_in(&menu, window, |this, _, event: &MenuEvent, window, cx| {
            let Some(open) = this.menu.take() else {
                return;
            };
            if let MenuEvent::Picked(id, _) = event {
                this.run_action(id, open.target, open.rows, window, cx);
            }
            cx.notify();
        });
        self.menu = Some(OpenMenu {
            rows: self.chosen(),
            target,
            anchor: at,
            menu,
            _events: events,
        });
        self.rebuild(cx);
    }
    fn run_action(
        &mut self,
        id: &str,
        target: Target,
        rows: Vec<(String, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match id {
            "new-file" => self.start_create(false, Some(target.path), window, cx),
            "new-folder" => self.start_create(true, Some(target.path), window, cx),
            "cut" | "copy" if !target.root => self.hold(id == "cut", rows, cx),
            "paste" => self.paste(target.path, window, cx),
            "duplicate" => self.duplicate(target.path, window, cx),
            "copy-path" => {
                let paths: Vec<String> = rows.into_iter().map(|(path, _)| path).collect();
                cx.write_to_clipboard(ClipboardItem::new_string(paths.join("\n")))
            }
            "copy-relative-path" => cx.write_to_clipboard(ClipboardItem::new_string(
                files::display_path(&target.path, Some(&self.cwd)),
            )),
            "rename" => self.start_rename(target.path, window, cx),
            "delete" => self.delete(rows, window, cx),
            "reveal" => self.reveal(target.path, window, cx),
            "git-ignore" if !target.root => self.ignore_locally(target, window, cx),
            "git-history" if !target.is_dir => cx.emit(ShowFileHistory {
                cwd: self.cwd.clone(),
                path: target.path,
            }),
            id if id.starts_with("send-db:") => cx.emit(SendFileToDatabase {
                path: target.path,
                source: id["send-db:".len()..].to_owned(),
            }),
            id if crate::plugin_buttons::is_pick(id) => {
                let mut args = serde_json::json!({
                    "place": crate::plugin_buttons::Place::FilesContext.as_str(),
                    "path": target.path,
                    "isDir": target.is_dir,
                });
                if !self.cwd.is_empty() {
                    args["project"] = serde_json::Value::from(self.cwd.clone());
                }
                crate::plugin_buttons::run_pick(id, args, cx);
            }
            id if id.starts_with("extra:") => cx.emit(ExtraAction {
                id: id.to_owned(),
                path: target.path,
            }),
            _ => {}
        }
    }

    /// The rows keyboard navigation walks: the root, then each entry shown.
    fn nav_rows(&self) -> Vec<(String, bool)> {
        let mut rows = vec![(self.cwd.clone(), true)];
        rows.extend(self.lines.iter().filter_map(|l| match l {
            Line::Entry { entry, .. } => Some((entry.path.clone(), entry.is_dir)),
            _ => None,
        }));
        rows
    }
    fn focus_row(&mut self, path: String, cx: &mut Context<Self>) {
        self.keyboard = true;
        if let Some(ix) = self
            .lines
            .iter()
            .position(|l| matches!(l, Line::Entry { entry, .. } if entry.path == path))
        {
            self.list.scroll_to_reveal_item(ix);
        }
        self.pick(path);
        cx.notify();
    }
    /// The paths of the rows an action applies to, one a line.
    fn chosen_paths(&self) -> String {
        let paths: Vec<String> = self.chosen().into_iter().map(|(path, _)| path).collect();
        paths.join("\n")
    }
    /// Shift with an arrow: grows or shrinks the selection by a row.
    fn extend(&mut self, delta: isize, cx: &mut Context<Self>) {
        let rows = self.nav_rows();
        let Some(ix) = (self.selected.as_ref())
            .and_then(|selected| rows.iter().position(|(path, _)| path == selected))
        else {
            return self.step(delta, cx);
        };
        let next = (ix as isize + delta).clamp(1, rows.len() as isize - 1) as usize;
        let Some((path, _)) = rows.get(next).cloned() else {
            return;
        };
        self.keyboard = true;
        if let Some(ix) = (self.lines.iter())
            .position(|l| matches!(l, Line::Entry { entry, .. } if entry.path == path))
        {
            self.list.scroll_to_reveal_item(ix);
        }
        self.mark_to(path, cx);
    }
    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let rows = self.nav_rows();
        let current = self.selected.clone().unwrap_or_else(|| self.cwd.clone());
        let ix = rows.iter().position(|(p, _)| *p == current);
        let next = match ix {
            None if delta > 0 => 0,
            None => rows.len() - 1,
            Some(ix) => (ix as isize + delta).clamp(0, rows.len() as isize - 1) as usize,
        };
        if let Some((path, _)) = rows.get(next).cloned() {
            self.focus_row(path, cx);
        }
    }
    fn page(&self, window: &Window) -> isize {
        let height = self.list.viewport_bounds().size.height.as_f32();
        let _ = window;
        ((height / ROW).floor() as isize - 1).max(1)
    }
    fn current(&self) -> (String, bool) {
        let path = self.selected.clone().unwrap_or_else(|| self.cwd.clone());
        let is_dir = self.is_dir_at(&path);
        (path, is_dir)
    }
    fn activate(&mut self, cx: &mut Context<Self>) {
        let (path, is_dir) = self.current();
        if is_dir {
            self.toggle(&path, cx);
        } else {
            cx.emit(OpenFile {
                path,
                preview: false,
            });
        }
    }
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) {
            return;
        }
        let keystroke = &event.keystroke;
        let m = &keystroke.modifiers;
        if m.control || m.alt || m.platform || m.function {
            return;
        }
        if keystroke.key == "space" {
            self.activate(cx);
            cx.stop_propagation();
            return;
        }
        // Type a name prefix to jump to the next matching row; repeating one
        // letter cycles through its matches.
        let Some(ch) = keystroke
            .key_char
            .as_ref()
            .filter(|c| c.chars().count() == 1)
        else {
            return;
        };
        let now = Instant::now();
        let fresh = self
            .typeahead
            .1
            .is_none_or(|at| now.duration_since(at).as_millis() > 700);
        if fresh {
            self.typeahead.0 = ch.clone();
        } else {
            self.typeahead.0.push_str(ch);
        }
        self.typeahead.1 = Some(now);
        let lower = self.typeahead.0.to_lowercase();
        let first = lower.chars().next().unwrap_or_default();
        let cycling = lower.chars().all(|c| c == first);
        let needle = if cycling { first.to_string() } else { lower };
        let rows = self.nav_rows();
        let current = self.selected.clone().unwrap_or_else(|| self.cwd.clone());
        let ix = rows.iter().position(|(p, _)| *p == current);
        let start = if cycling {
            ix.map_or(0, |i| i + 1)
        } else {
            ix.unwrap_or(0)
        };
        let ordered = rows[start.min(rows.len())..]
            .iter()
            .chain(&rows[..start.min(rows.len())]);
        if let Some((path, _)) = ordered
            .filter(|(p, _)| *p != self.cwd)
            .find(|(p, _)| basename(p).to_lowercase().starts_with(&needle))
            .cloned()
        {
            self.focus_row(path, cx);
        }
        cx.stop_propagation();
    }

    fn header_icon(
        id: &'static str,
        label: SharedString,
        path: &'static str,
        enabled: bool,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Button)
            .aria_label(label)
            .group(id)
            .h(px(24.))
            .min_w_0()
            .flex_1()
            .self_center()
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .when(!enabled, |d| d.opacity(0.4))
            .when(enabled, |d| d.hover(|s| s.bg(content(0.05))))
            .child(icon(path, 14.).text_color(content(0.5)).when(enabled, |i| {
                i.group_hover(id, |s| s.text_color(content(1.)))
            }))
    }

    fn line(&self, ix: usize, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let statuses = &self.git.read(cx).statuses;
        let pad = |depth: usize| px(28. + depth as f32 * 12.);
        match self.lines[ix].clone() {
            Line::Note { depth, text } => div()
                .pl(pad(depth))
                .pr_2()
                .truncate()
                .text_size(px(12.))
                .text_color(content(0.5))
                .child(text)
                .into_any_element(),
            Line::Issue { depth, text, error } => div()
                .pl(pad(depth))
                .pr_2()
                .pb_1()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(rgb(if error { RED_400 } else { AMBER_400 }))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .children(text.into_iter().map(|(t, bold)| {
                            div()
                                .when(bold, |d| d.font_weight(FontWeight::SEMIBOLD))
                                .child(t)
                        })),
                )
                .into_any_element(),
            Line::Name { depth, is_dir } => {
                let leaf = files::leaf_name(&self.name_input.read(cx).content);
                div()
                    .key_context("ExplorerName")
                    .on_action(cx.listener(|this, _: &CancelName, window, cx| {
                        this.finish_name(false, window, cx)
                    }))
                    .h(px(ROW))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_1()
                    .bg(content(0.1))
                    .pl(px(8. + depth as f32 * 12.))
                    .pr_2()
                    .child(
                        div()
                            .size_4()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(is_dir, |d| {
                                d.child(icon("chevron-right", 14.).text_color(content(0.5)))
                            }),
                    )
                    .child(file_type_icon(&leaf, is_dir, false, 16.))
                    .child(
                        div()
                            .h(px(20.))
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .items_center()
                            .rounded_sm()
                            .bg(content(0.1))
                            .border_1()
                            .border_color(accent_color())
                            .px_1()
                            .text_size(px(ENTRY_FONT_SIZE))
                            .text_color(content(1.))
                            .when(self.name_busy, |d| d.opacity(0.5))
                            .child(self.name_input.clone()),
                    )
                    .into_any_element()
            }
            Line::Entry { entry, depth, open } => {
                let lead = self.selected.as_deref() == Some(entry.path.as_str());
                let selected = lead || self.marked.contains(&entry.path);
                let cut = (self.clip.as_ref())
                    .is_some_and(|c| c.cut && c.items.iter().any(|(path, _)| *path == entry.path));
                let over = self.drag_over.as_deref() == Some(entry.path.as_str());
                let status = if entry.is_dir {
                    statuses.dirs.get(&entry.path)
                } else {
                    statuses.files.get(&entry.path)
                };
                let git_color = status.and_then(|s| status_color(s));
                let path = entry.path.clone();
                let menu_path = entry.path.clone();
                let drop_path = entry.path.clone();
                let over_path = entry.path.clone();
                let is_dir = entry.is_dir;
                let name = entry.name.clone();
                div()
                    .id(("explorer-row", ix))
                    .debug_selector(move || format!("explorer-row-{name}"))
                    .role(Role::TreeItem)
                    .aria_label(SharedString::from(entry.path.clone()))
                    .when(is_dir, |d| d.aria_expanded(open))
                    .aria_selected(selected)
                    .h(px(ROW))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_1()
                    .pl(px(8. + depth as f32 * 12.))
                    .pr_2()
                    .text_size(px(ENTRY_FONT_SIZE))
                    .line_height(px(ENTRY_FONT_SIZE))
                    .text_color(content(1.))
                    .when(selected || over, |d| d.bg(selection()))
                    .when(!selected && !over, |d| d.hover(|s| s.bg(content(0.05))))
                    .when(lead && focused && self.keyboard, |d| {
                        d.border_1().border_color(accent_color().opacity(0.4))
                    })
                    .when(cut, |d| d.opacity(0.5))
                    .when(!is_dir, |d| {
                        d.on_drag(DraggedFile(PathBuf::from(&entry.path)), |file, _, _, cx| {
                            cx.new(|_| file.clone())
                        })
                    })
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(
                        cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                            this.keyboard = false;
                            window.focus(&this.focus, cx);
                            // Shift and Cmd select rows and open nothing.
                            let modifiers = event.modifiers();
                            if modifiers.shift {
                                return this.mark_to(path.clone(), cx);
                            }
                            if modifiers.secondary() {
                                return this.toggle_mark(path.clone(), cx);
                            }
                            this.pick(path.clone());
                            cx.notify();
                            if is_dir {
                                this.toggle(&path, cx);
                            } else {
                                cx.emit(OpenFile {
                                    path: path.clone(),
                                    preview: event.click_count() < 2,
                                });
                            }
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.open_menu(
                                Target {
                                    path: menu_path.clone(),
                                    is_dir,
                                    root: false,
                                },
                                event.position,
                                window,
                                cx,
                            );
                        }),
                    )
                    .on_drag_move::<ExternalPaths>(cx.listener(
                        move |this, event: &gpui::DragMoveEvent<ExternalPaths>, _, cx| {
                            if event.bounds.contains(&event.event.position) {
                                let target = this.create_parent(Some(&over_path));
                                if this.drag_over.as_ref() != Some(&target) {
                                    this.drag_over = Some(target);
                                    cx.notify();
                                }
                            }
                        },
                    ))
                    .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                        this.drag_over = None;
                        let dest = this.create_parent(Some(&drop_path));
                        this.copy_external(paths.paths().to_vec(), dest, window, cx);
                    }))
                    .child(
                        div()
                            .size_4()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(is_dir, |d| {
                                d.child(
                                    icon(
                                        if open {
                                            "chevron-down"
                                        } else {
                                            "chevron-right"
                                        },
                                        14.,
                                    )
                                    .text_color(content(0.5)),
                                )
                            }),
                    )
                    .child(file_type_icon(&entry.name, is_dir, open, 16.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .line_height(px(ENTRY_FONT_SIZE * 1.4))
                            .when(entry.ignored, |d| d.italic().text_color(content(0.5)))
                            .when_some(git_color.filter(|_| !entry.ignored), |d, c| d.text_color(c))
                            .child(entry.name.clone()),
                    )
                    .into_any_element()
            }
        }
    }
}

impl Focusable for Explorer {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search
            .as_ref()
            .map_or_else(|| self.focus.clone(), |search| search.focus_handle(cx))
    }
}

impl Render for Explorer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(search) = &self.search {
            return crate::project_search::pane(search);
        }
        if !self.available() {
            return div()
                .px_3()
                .py_2()
                .text_size(px(12.))
                .text_color(content(0.5))
                .child("No project folder")
                .into_any_element();
        }
        let root_open = self.expanded.contains(&self.cwd);
        let all_collapsed = self.all_collapsed();
        let name: SharedString = basename(&self.cwd).to_uppercase().into();
        let root_selected = self.drag_over.as_deref() == Some(self.cwd.as_str());
        let focused = self.focus.contains_focused(window, cx);
        let entity = cx.entity();
        let cwd = self.cwd.clone();
        let menu = self
            .menu
            .as_ref()
            .map(|open| menu_popover(&open.menu, Anchor::Point(open.anchor), cx).gap(0.));
        div()
            .id("explorer")
            .role(Role::TabPanel)
            .aria_label("Explorer")
            .key_context("Explorer")
            .track_focus(&self.focus)
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .on_key_down(cx.listener(Self::on_key))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Up, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &ExtendDown, _, cx| this.extend(1, cx)))
            .on_action(cx.listener(|this, _: &ExtendUp, _, cx| this.extend(-1, cx)))
            .on_action(cx.listener(|this, _: &PageDown, window, cx| {
                let n = this.page(window);
                this.step(n, cx)
            }))
            .on_action(cx.listener(|this, _: &PageUp, window, cx| {
                let n = this.page(window);
                this.step(-n, cx)
            }))
            .on_action(cx.listener(|this, _: &First, _, cx| this.step(-isize::MAX / 2, cx)))
            .on_action(cx.listener(|this, _: &Last, _, cx| this.step(isize::MAX / 2, cx)))
            .on_action(cx.listener(|this, _: &Expand, _, cx| {
                let (path, is_dir) = this.current();
                if !is_dir {
                    return;
                }
                if !this.expanded.contains(&path) {
                    this.toggle(&path, cx);
                } else {
                    let rows = this.nav_rows();
                    if let Some(ix) = rows.iter().position(|(p, _)| *p == path)
                        && let Some((next, _)) = rows.get(ix + 1).cloned()
                        && parent_of(&next) == path
                    {
                        this.focus_row(next, cx);
                    }
                }
            }))
            .on_action(cx.listener(|this, _: &Collapse, _, cx| {
                let (path, is_dir) = this.current();
                if is_dir && this.expanded.contains(&path) {
                    this.toggle(&path, cx);
                } else if path != this.cwd {
                    this.focus_row(parent_of(&path), cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Activate, _, cx| this.activate(cx)))
            .on_action(cx.listener(|this, _: &OpenSelected, _, cx| this.activate(cx)))
            .on_action(cx.listener(|this, _: &Rename, window, cx| {
                let (path, _) = this.current();
                this.start_rename(path, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &Delete, window, cx| this.delete(this.chosen(), window, cx)),
            )
            .on_action(cx.listener(|this, _: &ClearCut, _, cx| {
                if this.clip.as_ref().is_some_and(|c| c.cut) {
                    this.clip = None;
                    this.rebuild(cx);
                } else if !this.marked.is_empty() {
                    this.marked.clear();
                    cx.notify();
                } else {
                    cx.propagate();
                }
            }))
            .on_action(
                cx.listener(|this, _: &CopyEntry, _, cx| this.hold(false, this.chosen(), cx)),
            )
            .on_action(cx.listener(|this, _: &CutEntry, _, cx| this.hold(true, this.chosen(), cx)))
            .on_action(cx.listener(|this, _: &PasteEntry, window, cx| {
                let (path, _) = this.current();
                this.paste(path, window, cx)
            }))
            .on_action(cx.listener(|this, _: &CopyPath, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(this.chosen_paths()));
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.open_menu(
                        Target {
                            path: this.cwd.clone(),
                            is_dir: true,
                            root: true,
                        },
                        event.position,
                        window,
                        cx,
                    );
                }),
            )
            .child(
                pane_header("explorer-header", "Explorer")
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .child(
                        Self::header_icon("explorer-new-file", "New File".into(), "file-add", true)
                            .on_click(cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                                if this.new_file_menu {
                                    cx.emit(NewFilePressed(event.position()));
                                } else {
                                    this.start_create(false, None, window, cx)
                                }
                            })),
                    )
                    .child(
                        Self::header_icon(
                            "explorer-new-folder",
                            "New Folder".into(),
                            "folder-add",
                            true,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_create(true, None, window, cx)
                        })),
                    )
                    .child(
                        Self::header_icon(
                            "explorer-collapse",
                            if all_collapsed {
                                "Expand All"
                            } else {
                                "Collapse All"
                            }
                            .into(),
                            if all_collapsed {
                                "unfold-vertical"
                            } else {
                                "fold-vertical"
                            },
                            true,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_all(cx))),
                    )
                    .when(self.git_tools, |d| {
                        d.child(
                            Self::header_icon(
                                "explorer-show-ignored",
                                if self.show_excluded {
                                    "Hide ignored files"
                                } else {
                                    "Show ignored files"
                                }
                                .into(),
                                "eye",
                                true,
                            )
                            .when(self.show_excluded, |d| d.bg(content(0.1)))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ToggleExcluded))),
                        )
                    })
                    .child(
                        Self::header_icon(
                            "explorer-search",
                            format!("Search in files ({MOD}Shift+F)").into(),
                            "search",
                            true,
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.open_search(window, cx))),
                    ),
            )
            .child(
                div()
                    .h(px(32.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .id("explorer-root")
                            .role(Role::TreeItem)
                            .aria_label(SharedString::from(cwd.clone()))
                            .aria_expanded(root_open)
                            .h_full()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap_1()
                            .pl_2()
                            .when(root_selected, |d| d.bg(selection()))
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default()
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                window.focus(&this.focus, cx);
                                let cwd = this.cwd.clone();
                                this.pick(cwd.clone());
                                this.toggle(&cwd, cx);
                            }))
                            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                                this.drag_over = None;
                                let dest = this.cwd.clone();
                                this.copy_external(paths.paths().to_vec(), dest, window, cx);
                            }))
                            .child(
                                div()
                                    .size_4()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        icon(
                                            if root_open {
                                                "chevron-down"
                                            } else {
                                                "chevron-right"
                                            },
                                            14.,
                                        )
                                        .text_color(content(0.5)),
                                    ),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(content(0.5))
                                    .child(name),
                            ),
                    ),
            )
            .child(
                div()
                    .id("explorer-tree")
                    .role(Role::Tree)
                    .flex_1()
                    .min_h_0()
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                        this.drag_over = None;
                        let dest = this.cwd.clone();
                        this.copy_external(paths.paths().to_vec(), dest, window, cx);
                    }))
                    .when(root_open, |d| {
                        d.child(
                            list(self.list.clone(), move |ix, _, cx| {
                                entity.update(cx, |this, cx| this.line(ix, focused, cx))
                            })
                            .size_full(),
                        )
                    }),
            )
            .children(menu)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn the_fold_button_opens_every_folder_when_none_is_open_and_closes_them_otherwise(
        cx: &mut gpui::TestAppContext,
    ) {
        let root = tempfile::tempdir().unwrap();
        let cwd = root.path().canonicalize().unwrap();
        let cwd = cwd.to_string_lossy().into_owned();
        std::fs::create_dir_all(format!("{cwd}/src/shell/panes")).unwrap();
        std::fs::create_dir_all(format!("{cwd}/docs")).unwrap();
        std::fs::create_dir_all(format!("{cwd}/.git/objects")).unwrap();
        std::fs::write(format!("{cwd}/src/shell/panes/file.rs"), "").unwrap();
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |window, cx| {
                let git = cx.new(|cx| ProjectGit::new(cwd.clone(), cx));
                cx.new(|cx| Explorer::new(git, window, cx))
            })
            .unwrap()
        });
        window
            .update(cx, |explorer, _, cx| explorer.set_enabled(true, cx))
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |explorer, _, cx| {
                assert!(explorer.all_collapsed());
                explorer.toggle_all(cx);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |explorer, _, cx| {
                for folder in ["src", "src/shell", "src/shell/panes", "docs"] {
                    assert!(explorer.expanded.contains(&format!("{cwd}/{folder}")), "{folder}");
                }
                assert!((explorer.lines.iter()).any(|line| matches!(
                    line,
                    Line::Entry { entry, .. } if entry.path == format!("{cwd}/src/shell/panes/file.rs")
                )));
                // Git's own folder is not walked.
                assert!(!explorer.expanded.contains(&format!("{cwd}/.git")));
                assert!(!explorer.all_collapsed());
                explorer.toggle_all(cx);
                assert_eq!(explorer.expanded, HashSet::from([cwd.clone()]));
                // One folder open by hand is enough for the button to close.
                explorer.toggle(&format!("{cwd}/docs"), cx);
                explorer.toggle_all(cx);
                assert!(explorer.all_collapsed());
            })
            .unwrap();
    }

    #[gpui::test]
    fn the_tree_follows_the_file_in_front_and_leaves_closed_folders_closed(
        cx: &mut gpui::TestAppContext,
    ) {
        let root = tempfile::tempdir().unwrap();
        let cwd = root.path().canonicalize().unwrap();
        let cwd = cwd.to_string_lossy().into_owned();
        std::fs::create_dir_all(format!("{cwd}/src/shell")).unwrap();
        std::fs::write(format!("{cwd}/src/shell/panes.rs"), "").unwrap();
        std::fs::write(format!("{cwd}/Cargo.toml"), "").unwrap();
        let file = format!("{cwd}/src/shell/panes.rs");
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |window, cx| {
                let git = cx.new(|cx| ProjectGit::new(cwd.clone(), cx));
                cx.new(|cx| Explorer::new(git, window, cx))
            })
            .unwrap()
        });
        let shown = |explorer: &Explorer, path: &str| {
            (explorer.lines.iter())
                .any(|l| matches!(l, Line::Entry { entry, .. } if entry.path == path))
        };
        // Followed while the tree is hidden: shown as soon as it is not.
        window
            .update(cx, |explorer, _, cx| {
                explorer.follow(&file, cx);
                assert_eq!(explorer.selected, None);
                explorer.set_enabled(true, cx);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |explorer, _, cx| {
                assert_eq!(explorer.selected.as_deref(), Some(file.as_str()));
                assert!(explorer.expanded.contains(&format!("{cwd}/src/shell")));
                assert!(shown(explorer, &file), "its folders were read and opened");
                assert!(!explorer.front_pending, "and its row scrolled to");
                // A folder closed by hand stays closed while the same file
                // is in front, however often the editor says so.
                explorer.toggle(&format!("{cwd}/src"), cx);
                explorer.follow(&file, cx);
                assert!(!shown(explorer, &file));
                // Another file in front moves the selection.
                explorer.follow(&format!("{cwd}/Cargo.toml"), cx);
                assert_eq!(
                    explorer.selected.as_deref(),
                    Some(format!("{cwd}/Cargo.toml").as_str())
                );
                // A file of another project changes nothing here.
                explorer.follow("/elsewhere/notes.md", cx);
                assert_eq!(
                    explorer.selected.as_deref(),
                    Some(format!("{cwd}/Cargo.toml").as_str())
                );
                // Asked for by name, the first file's folders open again.
                explorer.show(&file, cx);
                assert!(shown(explorer, &file));
                assert_eq!(explorer.selected.as_deref(), Some(file.as_str()));
            })
            .unwrap();
    }

    #[gpui::test]
    fn ignoring_locally_is_offered_for_what_git_does_not_track_and_hides_it(
        cx: &mut gpui::TestAppContext,
    ) {
        let root = tempfile::tempdir().unwrap();
        let cwd = root.path().canonicalize().unwrap();
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(&cwd)
                    .env("GIT_AUTHOR_NAME", "t")
                    .env("GIT_AUTHOR_EMAIL", "t@t")
                    .env("GIT_COMMITTER_NAME", "t")
                    .env("GIT_COMMITTER_EMAIL", "t@t")
                    .status()
                    .unwrap()
                    .success()
            );
        };
        git(&["init", "--quiet"]);
        std::fs::write(cwd.join("a.txt"), "one\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "--quiet", "-m", "first"]);
        std::fs::write(cwd.join("a.txt"), "one\ntwo\n").unwrap();
        std::fs::write(cwd.join("mine.txt"), "x\n").unwrap();
        std::fs::create_dir_all(cwd.join("scratch")).unwrap();
        std::fs::write(cwd.join("scratch/note.txt"), "x\n").unwrap();
        let cwd = cwd.to_string_lossy().into_owned();
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |window, cx| {
                let git = cx.new(|cx| ProjectGit::new(cwd.clone(), cx));
                cx.new(|cx| Explorer::new(git, window, cx))
            })
            .unwrap()
        });
        let settle = |cx: &mut gpui::TestAppContext| {
            for _ in 0..5 {
                cx.executor()
                    .advance_clock(std::time::Duration::from_millis(300));
                cx.run_until_parked();
            }
        };
        window
            .update(cx, |explorer, _, cx| explorer.set_enabled(true, cx))
            .unwrap();
        settle(cx);
        let target = |name: &str, is_dir: bool| Target {
            path: format!("{cwd}/{name}"),
            is_dir,
            root: false,
        };
        window
            .update(cx, |explorer, window, cx| {
                assert!(explorer.has_untracked(&target("mine.txt", false), cx));
                assert!(explorer.has_untracked(&target("scratch", true), cx));
                assert!(!explorer.has_untracked(&target("a.txt", false), cx));
                explorer.run_action(
                    "git-ignore",
                    target("mine.txt", false),
                    Vec::new(),
                    window,
                    cx,
                );
            })
            .unwrap();
        settle(cx);
        window
            .update(cx, |explorer, window, cx| {
                assert!(!explorer.has_untracked(&target("mine.txt", false), cx));
                explorer.run_action(
                    "git-ignore",
                    target("scratch", true),
                    Vec::new(),
                    window,
                    cx,
                );
            })
            .unwrap();
        settle(cx);
        window
            .update(cx, |explorer, _, cx| {
                assert!(!explorer.has_untracked(&target("scratch", true), cx));
            })
            .unwrap();
        let exclude = std::fs::read_to_string(format!("{cwd}/.git/info/exclude")).unwrap();
        assert!(exclude.ends_with("/mine.txt\n/scratch/\n"), "{exclude}");
        assert!(std::path::Path::new(&format!("{cwd}/mine.txt")).exists());
    }

    #[gpui::test]
    fn a_rebuild_keeps_the_tree_where_it_was_scrolled(cx: &mut gpui::TestAppContext) {
        let root = tempfile::tempdir().unwrap();
        let cwd = root.path().canonicalize().unwrap();
        let cwd = cwd.to_string_lossy().into_owned();
        for ix in 0..40 {
            std::fs::create_dir_all(format!("{cwd}/dir{ix:02}")).unwrap();
        }
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |window, cx| {
                let git = cx.new(|cx| ProjectGit::new(cwd.clone(), cx));
                cx.new(|cx| Explorer::new(git, window, cx))
            })
            .unwrap()
        });
        window
            .update(cx, |explorer, _, cx| explorer.set_enabled(true, cx))
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |explorer, _, cx| {
                assert!(explorer.lines.len() >= 40);
                let scrolled = gpui::ListOffset {
                    item_ix: 30,
                    offset_in_item: px(4.),
                };
                explorer.list.scroll_to(scrolled);
                // What a right click on a row does to the tree.
                explorer.rebuild(cx);
                let top = explorer.list.logical_scroll_top();
                assert_eq!(
                    (top.item_ix, top.offset_in_item),
                    (scrolled.item_ix, scrolled.offset_in_item)
                );
            })
            .unwrap();
    }

    /// A tree of `files` at the root of a new folder, shown and read.
    fn tree_of(
        files: &[&str],
        cx: &mut gpui::TestAppContext,
    ) -> (tempfile::TempDir, String, gpui::WindowHandle<Explorer>) {
        let root = tempfile::tempdir().unwrap();
        let cwd = root.path().canonicalize().unwrap();
        let cwd = cwd.to_string_lossy().into_owned();
        std::fs::create_dir_all(format!("{cwd}/dest")).unwrap();
        for file in files {
            std::fs::write(format!("{cwd}/{file}"), *file).unwrap();
        }
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |window, cx| {
                let git = cx.new(|cx| ProjectGit::new(cwd.clone(), cx));
                cx.new(|cx| Explorer::new(git, window, cx))
            })
            .unwrap()
        });
        window
            .update(cx, |explorer, _, cx| explorer.set_enabled(true, cx))
            .unwrap();
        cx.run_until_parked();
        (root, cwd, window)
    }

    #[gpui::test]
    fn cmd_and_shift_clicks_select_rows_together_without_opening_them(
        cx: &mut gpui::TestAppContext,
    ) {
        let (_root, _, window) = tree_of(&["a.rs", "b.rs", "c.rs", "d.rs", "e.rs"], cx);
        let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let _opens = cx.update(|cx| {
            let opened = opened.clone();
            cx.subscribe(
                &window.entity(cx).unwrap(),
                move |_, event: &OpenFile, _| {
                    opened
                        .borrow_mut()
                        .push((basename(&event.path).to_owned(), event.preview));
                },
            )
        });
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        let click =
            |name: &str, modifiers: gpui::Modifiers, visual: &mut gpui::VisualTestContext| {
                let row =
                    visual.debug_bounds(Box::leak(format!("explorer-row-{name}").into_boxed_str()));
                visual.simulate_click(row.unwrap().center(), modifiers);
                visual.run_until_parked();
            };
        let marked = |visual: &mut gpui::VisualTestContext| {
            window
                .update(visual, |explorer, _, _| {
                    let rows = explorer.chosen().into_iter();
                    rows.map(|(path, _)| basename(&path).to_owned())
                        .collect::<Vec<_>>()
                })
                .unwrap()
        };
        let shift = gpui::Modifiers {
            shift: true,
            ..Default::default()
        };
        let cmd = gpui::Modifiers::secondary_key();
        click("b.rs", Default::default(), visual);
        assert_eq!(*opened.borrow(), [("b.rs".to_owned(), true)]);
        // Shift selects the rows between, in the tree's order.
        click("d.rs", shift, visual);
        assert_eq!(marked(visual), ["b.rs", "c.rs", "d.rs"]);
        // A second Shift click starts from the same row, the other way too.
        click("a.rs", shift, visual);
        assert_eq!(marked(visual), ["a.rs", "b.rs"]);
        // Cmd adds a row and takes one out.
        click("e.rs", cmd, visual);
        assert_eq!(marked(visual), ["a.rs", "b.rs", "e.rs"]);
        click("b.rs", cmd, visual);
        assert_eq!(marked(visual), ["a.rs", "e.rs"]);
        // None of those clicks opened a file.
        assert_eq!(opened.borrow().len(), 1);
        // A plain click selects its row alone again.
        click("c.rs", Default::default(), visual);
        assert_eq!(marked(visual), ["c.rs"]);
        assert_eq!(opened.borrow().len(), 2);
    }

    #[gpui::test]
    fn copy_cut_and_delete_act_on_every_selected_row(cx: &mut gpui::TestAppContext) {
        let (_root, cwd, window) = tree_of(&["a.rs", "b.rs", "c.rs", "d.rs"], cx);
        let at = |name: &str| format!("{cwd}/{name}");
        let exists = |name: &str| Path::new(&format!("{cwd}/{name}")).exists();
        window
            .update(cx, |explorer, window, cx| {
                explorer.pick(at("a.rs"));
                explorer.mark_to(at("b.rs"), cx);
                explorer.hold(false, explorer.chosen(), cx);
                explorer.paste(at("dest"), window, cx);
            })
            .unwrap();
        cx.run_until_parked();
        assert!(exists("dest/a.rs") && exists("dest/b.rs"));
        assert!(exists("a.rs") && exists("b.rs"));
        window
            .update(cx, |explorer, window, cx| {
                explorer.pick(at("c.rs"));
                explorer.toggle_mark(at("d.rs"), cx);
                explorer.hold(true, explorer.chosen(), cx);
                explorer.paste(at("dest"), window, cx);
            })
            .unwrap();
        cx.run_until_parked();
        assert!(exists("dest/c.rs") && exists("dest/d.rs"));
        assert!(!exists("c.rs") && !exists("d.rs"));
        window
            .update(cx, |explorer, window, cx| {
                assert!(explorer.clip.is_none());
                explorer.pick(at("a.rs"));
                explorer.toggle_mark(at("b.rs"), cx);
                explorer.delete(explorer.chosen(), window, cx);
            })
            .unwrap();
        cx.run_until_parked();
        // One question for all of them.
        assert!(cx.has_pending_prompt());
        assert!(exists("a.rs") && exists("b.rs"));
        cx.simulate_prompt_answer("OK");
        cx.run_until_parked();
        assert!(!exists("a.rs") && !exists("b.rs"));
        assert!(exists("dest/a.rs"));
        window
            .update(cx, |explorer, _, _| assert!(explorer.marked.is_empty()))
            .unwrap();
    }

    #[gpui::test]
    fn a_new_file_opens_once_it_is_named_and_a_new_folder_does_not(cx: &mut gpui::TestAppContext) {
        let (_root, cwd, window) = tree_of(&["a.rs"], cx);
        let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let _opens = cx.update(|cx| {
            let opened = opened.clone();
            cx.subscribe(
                &window.entity(cx).unwrap(),
                move |_, event: &OpenFile, _| {
                    opened
                        .borrow_mut()
                        .push((event.path.clone(), event.preview));
                },
            )
        });
        let create = |is_dir: bool, name: &str, cx: &mut gpui::TestAppContext| {
            window
                .update(cx, |explorer, window, cx| {
                    explorer.start_create(is_dir, Some(cwd.clone()), window, cx);
                    (explorer.name_input).update(cx, |input, cx| input.set_text(name.into(), cx));
                    explorer.finish_name(true, window, cx);
                })
                .unwrap();
            cx.run_until_parked();
        };
        create(true, "notes", cx);
        assert!(opened.borrow().is_empty());
        create(false, "new.rs", cx);
        // Kept open, not a preview: the shell gives it the keyboard.
        assert_eq!(*opened.borrow(), [(format!("{cwd}/new.rs"), false)]);
        assert!(Path::new(&format!("{cwd}/new.rs")).is_file());
    }
}
