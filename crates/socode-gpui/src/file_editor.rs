//! Native FileEditor/FilePane previews. Disk work and syntax parsing stay off
//! the UI thread; drafts, selections and scrolling belong to each live tab.
use crate::{
    git_status::{GitChanged, ProjectGit},
    input::{self, Input},
    right_panel::{icon_action, stroke},
    theme::*,
    transcript::TranscriptView,
};
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, Image, ImageCacheError,
    ImageFormat, ImageSource, KeyBinding, ObjectFit, PromptLevel, RenderImage, Role, SharedString,
    Subscription, Task, Window, actions, div, img, prelude::*, px, rgb,
};
use socode_core::files::document::{self, Document, FileStamp, TextDocument};
use std::{path::PathBuf, sync::Arc, time::Duration};

/// How often a visible editor checks its file on disk.
const FILE_POLL: Duration = Duration::from_secs(2);
/// A watched checkout's Git state is still read this often, in case an event
/// went missing.
const GIT_REPAIR: Duration = Duration::from_secs(30);

mod chrome;
mod context_menu;
mod diff;
#[cfg(test)]
mod extension_tests;
mod extensions;
mod git_actions;
mod media;
#[cfg(test)]
#[path = "file_editor/tests.rs"]
mod parity_tests;
mod plugin_editor;
mod run_actions;
mod search;
mod selection;
mod sql_actions;

actions!(
    file_editor,
    [
        ToggleAutosave,
        ToggleWordWrap,
        ReloadFile,
        Save,
        Find,
        Replace,
        FindNext,
        FindPrevious,
        DismissSearch,
        MatchCase,
        WholeWord,
        Regex,
        Format,
        PreviousChange,
        NextChange,
        RevertAllChanges,
        NavigateBack,
        NavigateForward,
        RunFile,
        DebugFile,
        RunAtCaret,
        DebugAtCaret,
        ExecuteSql,
        ExplainSql,
        ToggleBlame,
        ShowLineHistory,
        OpenOnRemote,
        CompareWithClipboard,
        GoToLine
    ]
);
pub(crate) fn bind(cx: &mut App) {
    let m = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    cx.bind_keys([
        KeyBinding::new(&format!("{m}-s"), Save, Some("FileEditor")),
        KeyBinding::new(&format!("{m}-f"), Find, Some("FileEditor")),
        KeyBinding::new(&format!("{m}-l"), GoToLine, Some("FileEditor")),
        KeyBinding::new(&format!("{m}-alt-f"), Replace, Some("FileEditor")),
        KeyBinding::new("alt-shift-f", Format, Some("FileEditor")),
        KeyBinding::new("alt-z", ToggleWordWrap, Some("FileEditor")),
        KeyBinding::new("alt-c", MatchCase, Some("FileEditor")),
        KeyBinding::new("alt-w", WholeWord, Some("FileEditor")),
        KeyBinding::new("alt-r", Regex, Some("FileEditor")),
        KeyBinding::new("f3", FindNext, Some("FileEditor")),
        KeyBinding::new("shift-f3", FindPrevious, Some("FileEditor")),
        KeyBinding::new("ctrl-alt-shift-up", PreviousChange, Some("FileEditor")),
        KeyBinding::new("ctrl-alt-shift-down", NextChange, Some("FileEditor")),
        KeyBinding::new("ctrl-shift-r", RunAtCaret, Some("FileEditor")),
        KeyBinding::new("ctrl-shift-d", DebugAtCaret, Some("FileEditor")),
        // On the code input itself, so it wins over the input's own
        // Composer binding for the key (bound earlier, at the same depth).
        KeyBinding::new(
            &format!("{m}-enter"),
            ExecuteSql,
            Some("FileEditor > CodeEditor"),
        ),
        KeyBinding::new(&format!("{m}-g"), FindNext, Some("FileEditor")),
        KeyBinding::new(&format!("{m}-shift-g"), FindPrevious, Some("FileEditor")),
        KeyBinding::new("escape", DismissSearch, Some("FileEditor")),
        KeyBinding::new("ctrl--", NavigateBack, Some("FileEditor")),
        KeyBinding::new("ctrl-shift--", NavigateForward, Some("FileEditor")),
        // As in JetBrains IDEs: back and forward over the places the caret
        // has been. Inside an editor these win over the workspace's pane
        // focus moves, which keep the keys everywhere else.
        KeyBinding::new(&format!("{m}-alt-left"), NavigateBack, Some("FileEditor")),
        KeyBinding::new(
            &format!("{m}-alt-right"),
            NavigateForward,
            Some("FileEditor"),
        ),
    ]);
}
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = file_editor, no_json)]
pub(crate) struct OpenPath(pub String);

/// File links may include a one-based line and column (`:12:4` or `#L12`).
pub(crate) fn file_location(raw: &str, cwd: &str) -> (String, Option<(usize, usize)>) {
    let mut path = raw.strip_prefix("file://").unwrap_or(raw).to_owned();
    let mut location = None;
    if let Some((file, line)) = path.rsplit_once("#L")
        && let Ok(line) = line.split('-').next().unwrap_or("").parse::<usize>()
    {
        location = Some((line.max(1), 1));
        path = file.into();
    } else if let Some((prefix, number)) = path.rsplit_once(':')
        && let Ok(last) = number.parse::<usize>()
    {
        if let Some((file, line)) = prefix.rsplit_once(':')
            && let Ok(line) = line.parse::<usize>()
        {
            location = Some((line.max(1), last.max(1)));
            path = file.into();
        } else {
            location = Some((last.max(1), 1));
            path = prefix.into();
        }
    }
    if raw.starts_with("file://") || raw.contains('%') {
        let bytes = path.as_bytes();
        let mut decoded = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at] == b'%'
                && at + 2 < bytes.len()
                && let Ok(hex) = std::str::from_utf8(&bytes[at + 1..at + 3])
                && let Ok(byte) = u8::from_str_radix(hex, 16)
            {
                decoded.push(byte);
                at += 3;
            } else {
                decoded.push(bytes[at]);
                at += 1;
            }
        }
        path = String::from_utf8_lossy(&decoded).into_owned();
    }
    let path = document::resolve_path(std::path::Path::new(&path), std::path::Path::new(cwd));
    (path.to_string_lossy().into_owned(), location)
}

pub(crate) enum FileEvent {
    Dirty,
    Saved,
    SaveFailed,
    WordWrap(bool),
    AddToChat(String),
    /// Selected text, for the console of this data source. Lines are 1-based.
    /// `run` asks the console to run it too.
    SendToDatabase {
        source: String,
        text: String,
        first_line: usize,
        last_line: usize,
        run: Option<crate::database::RunMode>,
    },
    /// The code menu asked for the file's versions.
    FileHistory {
        cwd: String,
        path: String,
        /// What to show instead of all versions (a line range, a commit, a
        /// comparison).
        request: Option<crate::file_history::Request>,
    },
    /// A code action renamed the file (or a folder above it): the editor
    /// now shows it under this path, buffer and all.
    Moved(String),
    /// A code action deleted the file.
    Deleted,
    /// The code menu asked for the file's row in the Explorer.
    ShowInExplorer(String),
}

/// The last settled result shown by the find bar, kept on screen while a new
/// search is running so the bar never flashes red.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SearchDisplay {
    count: usize,
    index: usize,
    empty: bool,
    invalid: bool,
}

impl SearchDisplay {
    pub(super) fn status(self) -> (String, bool, bool) {
        let count = if self.invalid {
            "Invalid regex".into()
        } else if self.empty {
            "No results".into()
        } else if self.count == 0 {
            String::new()
        } else {
            format!(
                "{} of {}{}",
                self.index + 1,
                self.count.min(999),
                if self.count > 999 { "+" } else { "" }
            )
        };
        let bad = self.invalid || self.empty;
        (count, bad, self.count > 0)
    }
}

/// Maps a byte offset from `old` into `new` by matching their common byte
/// prefix and suffix. Offsets inside the changed span clamp to the start of
/// the change; comparing raw bytes avoids UTF-8 boundary panics.
fn map_offset(offset: usize, old: &str, new: &str) -> usize {
    let (old, new) = (old.as_bytes(), new.as_bytes());
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let room = old.len().min(new.len()) - prefix;
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    let old_suffix = old.len() - suffix;
    let new_suffix = new.len() - suffix;
    if offset <= prefix {
        offset
    } else if offset >= old_suffix {
        new_suffix + (offset - old_suffix)
    } else {
        prefix
    }
}

/// One-shot request to land on the first diff change when a Changes tab opens,
/// waiting for both the document and the Git baseline to settle.
struct PendingChangeJump {
    wait_load: bool,
    wait_git: bool,
    scroll: u64,
    selection: std::ops::Range<usize>,
    content: SharedString,
}

pub(crate) struct FileEditor {
    pub path: String,
    git: Entity<ProjectGit>,
    cwd: String,
    git_original: Option<String>,
    git_staged: bool,
    git_line_ending: &'static str,
    git_task: Option<Task<()>>,
    analysis: Option<Task<()>>,
    /// The Tree-sitter parser and last tree, reused by each incremental pass.
    syntax: Arc<std::sync::Mutex<Option<crate::editor_syntax::Session>>>,
    focus: FocusHandle,
    pub input: Entity<Input>,
    /// The editor's right-click menu, while it is open.
    code_menu: Option<context_menu::CodeMenu>,
    /// Where the saved data sources are, to offer them for sending text to.
    pub(crate) database_dir: PathBuf,
    search: Entity<Input>,
    search_open: bool,
    replacement: Entity<Input>,
    /// The Go to Line field and whether its row is showing.
    goto: Entity<Input>,
    goto_open: bool,
    /// The editor takes the focus back on the next draw.
    refocus_editor: bool,
    match_case: bool,
    whole_word: bool,
    regex: bool,
    search_display: SearchDisplay,
    search_task: Option<Task<()>>,
    /// Set by single Replace so the `Changed` it triggers selects the next match.
    select_after_edit: bool,
    matches: Vec<crate::editor_analysis::SearchMatch>,
    autosave: Option<Task<()>>,
    formatting: Option<Task<()>>,
    /// Clears a passing message shown in `error`.
    notice: Option<Task<()>>,
    pub show_diff: bool,
    change_index: usize,
    match_index: usize,
    /// Byte offset of the current match in `match_text`, mapped across edits
    /// while `matches` is cleared.
    match_offset: usize,
    match_text: SharedString,
    document: Option<TextDocument>,
    disk_stamp: Option<FileStamp>,
    image: Option<Arc<Image>>,
    media: Option<Entity<media::MediaPreview>>,
    media_events: Option<Subscription>,
    /// Each edit renders a fresh sprite; the one it replaces is given back.
    svg_preview: Option<Arc<RenderImage>>,
    svg_failed: bool,
    svg_render: Option<Task<()>>,
    unsupported: Option<String>,
    error: Option<String>,
    disk_changed: bool,
    loading: bool,
    pub saving: bool,
    pub dirty: bool,
    visible: bool,
    preview: bool,
    markdown: Option<Entity<TranscriptView>>,
    markdown_source: SharedString,
    navigation: Option<(usize, usize)>,
    pending_change_jump: Option<PendingChangeJump>,
    /// The caret offset last reported to the navigation history, while the
    /// editor has focus. Losing focus forgets it, so coming back reports the
    /// place again and a return from another file is a step of its own.
    reported_caret: Option<usize>,
    /// This pane's part in the editor's extension points (`code_editor`).
    extensions: extensions::Extensions,
    /// A plugin's editor for this kind of file, and whether it shows
    /// (rather than the text, in Source).
    plugin_editor: Option<plugin_editor::PluginEditor>,
    plugin_view: bool,
    _subscriptions: Vec<Subscription>,
    poll: Option<Task<()>>,
}
impl EventEmitter<FileEvent> for FileEditor {}
impl Focusable for FileEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl FileEditor {
    pub(crate) fn new(path: String, git: Entity<ProjectGit>, cx: &mut Context<Self>) -> Self {
        let mut this = Self::new_deferred(path, git, cx);
        this.load(false, cx);
        this
    }
    pub(crate) fn new_deferred(
        path: String,
        git: Entity<ProjectGit>,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(Input::editor);
        let search = cx.new(|cx| {
            let mut field = Input::field("Find", "Find", content(0.35), cx);
            field.set_font_size(12.);
            field
        });
        let replacement = cx.new(|cx| {
            let mut field = Input::field("Replace", "Replace", content(0.35), cx);
            field.set_font_size(12.);
            field
        });
        let goto = cx.new(|cx| {
            let mut field = Input::field("Go to line", "Line:Column", content(0.35), cx);
            field.set_font_size(12.);
            field
        });
        let weak = cx.entity().downgrade();
        input.update(cx, |input, _| {
            input.set_editor_path(path.clone());
            input.delegate_context_menu(std::rc::Rc::new(move |at, window, cx| {
                let _ = weak.update(cx, |this, cx| this.open_code_menu(at, window, cx));
            }));
        });
        let subscriptions = vec![
            cx.subscribe(&input, |this, _, _: &input::Changed, cx| this.edited(cx)),
            // A plugin editor may come (plugins load after files restore) or go.
            cx.observe_global::<crate::plugins::Plugins>(|this, cx| this.plugins_changed(cx)),
            cx.subscribe(&input, |this, _, action: &input::CodeAction, cx| {
                let (index, stage) = match action {
                    input::CodeAction::Stage(index) => (*index, true),
                    input::CodeAction::Revert(index) => (*index, false),
                };
                this.change_index = index;
                this.apply_change(stage, cx);
            }),
            cx.observe(&input, |this, _, cx| {
                this.cancel_change_jump_if_interacted(cx);
                cx.notify();
            }),
            cx.subscribe(&input, |this, _, event: &input::EditorNotice, cx| {
                this.show_notice(event.0.clone(), cx)
            }),
            cx.subscribe(&input, |this, _, event: &input::Rejected, cx| {
                this.error = Some(event.0.into());
                cx.notify();
            }),
            cx.subscribe(&search, |this, _, _: &input::Changed, cx| {
                this.find_matches(true, cx)
            }),
            cx.subscribe(&search, |this, _, _: &input::Submitted, cx| {
                this.step_match(false, cx)
            }),
            cx.subscribe(&replacement, |this, _, _: &input::Changed, cx| {
                this.find_matches(true, cx)
            }),
            cx.subscribe(&replacement, |this, _, _: &input::Submitted, cx| {
                this.replace_matches(false, cx)
            }),
            cx.subscribe(&goto, |this, _, _: &input::Submitted, cx| {
                this.go_to_line(cx)
            }),
            cx.subscribe(&git, |this, git, _: &GitChanged, cx| {
                if this.visible && git.read(cx).project() == this.cwd {
                    this.refresh_git(cx);
                }
            }),
            cx.observe_global::<crate::settings::Preferences>(|this, cx| {
                let wrap = cx.global::<crate::settings::Preferences>().file_word_wrap;
                this.input
                    .update(cx, |input, cx| input.set_word_wrap(wrap, cx));
                this.schedule_autosave(cx);
                cx.notify();
            }),
        ];
        cx.on_release(|this, cx| {
            if let Some(image) = this.svg_preview.take() {
                cx.drop_image(image, None);
            }
        })
        .detach();
        let cwd = git.read(cx).project().to_owned();
        let extensions = extensions::Extensions::new(&path, &cwd, &input, cx);
        Self {
            path,
            cwd,
            extensions,
            git,
            git_original: None,
            git_staged: false,
            git_line_ending: "\n",
            git_task: None,
            analysis: None,
            syntax: Default::default(),
            focus: cx.focus_handle(),
            input,
            code_menu: None,
            database_dir: crate::data_dir().join("db"),
            search,
            search_open: false,
            replacement,
            goto,
            goto_open: false,
            refocus_editor: false,
            match_case: false,
            whole_word: false,
            regex: false,
            search_display: SearchDisplay::default(),
            search_task: None,
            select_after_edit: false,
            autosave: None,
            formatting: None,
            notice: None,
            show_diff: false,
            change_index: 0,
            matches: Vec::new(),
            match_index: 0,
            match_offset: 0,
            match_text: SharedString::default(),
            document: None,
            disk_stamp: None,
            image: None,
            media: None,
            media_events: None,
            svg_preview: None,
            svg_failed: false,
            svg_render: None,
            unsupported: None,
            error: None,
            disk_changed: false,
            loading: false,
            saving: false,
            dirty: false,
            visible: false,
            preview: false,
            plugin_editor: None,
            plugin_view: false,
            markdown: None,
            markdown_source: "".into(),
            navigation: None,
            pending_change_jump: None,
            reported_caret: None,
            _subscriptions: subscriptions,
            poll: None,
        }
    }
    pub(crate) fn navigate(&mut self, line: usize, column: usize, cx: &mut Context<Self>) {
        self.pending_change_jump = None;
        self.navigation = Some((line, column));
        self.apply_navigation(cx);
    }
    fn change_jump_snapshot(&self, cx: &App) -> (u64, std::ops::Range<usize>, SharedString) {
        let input = self.input.read(cx);
        (
            input.user_scroll(),
            input.selection_range(),
            input.content.clone(),
        )
    }
    fn sync_change_jump_snapshot(&mut self, cx: &App) {
        let (scroll, selection, content) = self.change_jump_snapshot(cx);
        if let Some(pending) = &mut self.pending_change_jump {
            pending.scroll = scroll;
            pending.selection = selection;
            pending.content = content;
        }
    }
    fn cancel_change_jump_if_interacted(&mut self, cx: &App) {
        let Some(pending) = &self.pending_change_jump else {
            return;
        };
        let (scroll, selection, content) = self.change_jump_snapshot(cx);
        if pending.scroll != scroll || pending.selection != selection || pending.content != content
        {
            self.pending_change_jump = None;
        }
    }
    fn settle_skipped_load(&mut self) {
        if !self.loading {
            if self.document.is_some() {
                if let Some(pending) = &mut self.pending_change_jump {
                    pending.wait_load = false;
                }
            } else {
                self.pending_change_jump = None;
            }
        }
    }
    /// Arms a one-shot jump to the first diff change once both the document
    /// and the Git baseline are loaded and analysed.
    pub(crate) fn jump_to_first_change(&mut self, cx: &mut Context<Self>) {
        if !self.show_diff {
            return;
        }
        self.navigation = None;
        let (scroll, selection, content) = self.change_jump_snapshot(cx);
        self.pending_change_jump = Some(PendingChangeJump {
            wait_load: true,
            wait_git: true,
            scroll,
            selection,
            content,
        });
        if self.visible {
            self.load(false, cx);
            self.settle_skipped_load();
            if self.pending_change_jump.is_some() {
                self.refresh_git(cx);
            }
        }
    }
    fn try_finish_change_jump(&mut self, cx: &mut Context<Self>) {
        self.cancel_change_jump_if_interacted(cx);
        let Some(pending) = &self.pending_change_jump else {
            return;
        };
        if pending.wait_load
            || pending.wait_git
            || self.document.is_none()
            || self.analysis.is_some()
        {
            return;
        }
        self.pending_change_jump = None;
        if !self.show_diff || self.git_original.is_none() {
            return;
        }
        if self.input.read(cx).editor_analysis().changes.is_empty() {
            return;
        }
        self.go_to_change(0, cx);
        self.reported_caret = Some(self.input.read(cx).caret());
    }
    /// Tells the navigation history where the caret is, so Back and Forward
    /// (⌘⌥← and ⌘⌥→) return to the places the user has been.
    /// The find bar as a test sees it: open, the query, the number of
    /// matches, and whether the find field and the editor have the keyboard.
    #[cfg(test)]
    pub(crate) fn find_state(
        &self,
        window: &Window,
        cx: &App,
    ) -> (bool, String, usize, bool, bool) {
        (
            self.search_open,
            self.search.read(cx).content.to_string(),
            self.matches.len(),
            self.search.focus_handle(cx).is_focused(window),
            self.input.focus_handle(cx).is_focused(window),
        )
    }
    fn report_caret(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.pending_change_jump.is_some() {
            return;
        }
        let focused = self.document.is_some()
            && !self.preview
            && self.input.focus_handle(cx).is_focused(window);
        if !focused {
            self.reported_caret = None;
            return;
        }
        let input = self.input.read(cx);
        let caret = input.caret();
        if self.reported_caret == Some(caret) || input.selection_dragging() {
            return;
        }
        self.reported_caret = Some(caret);
        let place =
            crate::code_editor::Location::of(&self.extensions.doc.path, &input.content, caret);
        let hub = crate::code_editor::hub(cx);
        cx.defer(move |cx| hub.update(cx, |hub, cx| hub.visit(place, cx)));
    }
    fn apply_navigation(&mut self, cx: &mut Context<Self>) {
        if self.document.is_none() {
            return;
        }
        let Some((line, column)) = self.navigation.take() else {
            return;
        };
        self.preview = false;
        self.input.update(cx, |input, cx| {
            let mut start = 0;
            for _ in 1..line.min(input.content.len() + 1) {
                if let Some(n) = input.content[start..].find('\n') {
                    start += n + 1;
                } else {
                    start = input.content.len();
                    break;
                }
            }
            let end = input.content[start..]
                .find('\n')
                .map_or(input.content.len(), |n| start + n);
            let at = start
                + input.content[start..end]
                    .char_indices()
                    .nth(column.saturating_sub(1))
                    .map_or(end - start, |(at, _)| at);
            input.select_range(at..at, cx);
        });
        cx.notify();
    }
    pub(crate) fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        let was = self.visible;
        self.visible = visible;
        if !visible {
            self.poll = None;
            self.code_menu = None;
        }
        if let Some(media) = &self.media {
            media.update(cx, |m, _| m.set_visible(visible));
        }
        if visible && !was {
            self.load(false, cx);
            self.settle_skipped_load();
            self.refresh_git(cx);
            self.start_polling(cx);
        }
    }
    fn start_polling(&mut self, cx: &mut Context<Self>) {
        self.poll = Some(cx.spawn(async move |this, cx| {
            let mut elapsed = Duration::ZERO;
            loop {
                cx.background_executor().timer(FILE_POLL).await;
                elapsed += FILE_POLL;
                if this
                    .update(cx, |this, cx| {
                        if this.saving {
                            return;
                        }
                        // A stage or commit leaves the file as it is. The
                        // project's Git status reports those, but only for
                        // the checkout it watches, so another one's file is
                        // read here while the app is in front.
                        let unwatched =
                            cx.active_window().is_some() && !this.git.read(cx).watches(&this.cwd);
                        let git_due = unwatched || elapsed >= GIT_REPAIR;
                        this.load_document(false, !git_due, cx);
                        if git_due {
                            this.refresh_git(cx);
                            elapsed = Duration::ZERO;
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }
    fn is_markdown(&self) -> bool {
        matches!(
            PathBuf::from(&self.path)
                .extension()
                .and_then(|s| s.to_str()),
            Some("md" | "mdx" | "markdown")
        )
    }
    fn load(&mut self, force: bool, cx: &mut Context<Self>) {
        self.load_document(force, false, cx);
    }
    /// Reads the file unless it is as last read. `update_git` reads its Git
    /// state again too when the file changed.
    fn load_document(&mut self, force: bool, update_git: bool, cx: &mut Context<Self>) {
        if self.loading || self.saving {
            return;
        }
        // A file an editor of bytes opens (a PNG with a drawing in it) is
        // read as bytes: as an image document it could not be saved.
        if self.opens_as_bytes(cx) {
            self.disk_stamp = None;
            self.pending_change_jump = None;
            self.load_plugin_bytes(force, cx);
            return;
        }
        self.loading = true;
        let path = PathBuf::from(&self.path);
        let previous = self.disk_stamp;
        // A version kept off the screen by unsaved edits loads once they are
        // undone, so it is read until then.
        let skip_unchanged = !force && !self.disk_changed;
        let work = cx.background_executor().spawn(async move {
            // Taken before the read: a write in between shows as a change.
            let stamp = document::file_stamp(&path);
            if skip_unchanged && stamp.is_some() && stamp == previous {
                return None;
            }
            let result = document::read_document(&path).and_then(media::prepare_document);
            Some((stamp, result))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                let Some((stamp, result)) = result else {
                    // The file is as last read: the load a jump waits for is done.
                    this.settle_skipped_load();
                    this.try_finish_change_jump(cx);
                    return;
                };
                this.disk_stamp = stamp.filter(|_| result.is_ok());
                if update_git && this.visible && stamp != previous {
                    this.refresh_git(cx);
                }
                match result {
                    Ok(Document::Text(doc)) => {
                        if !force
                            && this
                                .document
                                .as_ref()
                                .is_some_and(|old| old.disk == doc.disk)
                        {
                            if let Some(pending) = &mut this.pending_change_jump {
                                pending.wait_load = false;
                            }
                            this.try_finish_change_jump(cx);
                            return;
                        }
                        if this.dirty && !force {
                            this.disk_changed = true;
                            if let Some(pending) = &mut this.pending_change_jump {
                                pending.wait_load = false;
                            }
                            this.try_finish_change_jump(cx);
                            cx.notify();
                            return;
                        }
                        this.error = None;
                        this.disk_changed = false;
                        this.image = None;
                        this.media = None;
                        this.unsupported = None;
                        let first = this.document.is_none();
                        let text = doc.text.clone();
                        this.cancel_change_jump_if_interacted(cx);
                        this.document = Some(doc);
                        this.input.update(cx, |input, cx| {
                            input.reload_file(text, !first && !force, cx);
                        });
                        if let Some(pending) = &mut this.pending_change_jump {
                            pending.wait_load = false;
                        }
                        this.sync_change_jump_snapshot(cx);
                        this.document_loaded(cx);
                        if first {
                            this.attach_plugin_editor(cx);
                        } else {
                            this.sync_plugin_document(cx);
                        }
                        this.dirty = false;
                        if first
                            && !this.show_diff
                            && !this.has_plugin_editor()
                            && (this.is_markdown() || this.is_svg())
                        {
                            this.preview = cx
                                .try_global::<crate::settings::Preferences>()
                                .is_none_or(|prefs| prefs.file_view_mode != "source");
                        }
                        this.apply_navigation(cx);
                        this.update_preview(cx);
                        this.schedule_analysis(cx);
                        cx.emit(FileEvent::Dirty);
                    }
                    Ok(Document::Image {
                        bytes,
                        format,
                        width,
                        height,
                        original_size,
                    }) => {
                        this.pending_change_jump = None;
                        if this.dirty && !force {
                            this.disk_changed = true;
                            cx.notify();
                            return;
                        }
                        let byte_size = original_size;
                        let file_format = if format == "tiff" { "avif" } else { format };
                        let format = match format {
                            "jpeg" => ImageFormat::Jpeg,
                            "webp" => ImageFormat::Webp,
                            "gif" => ImageFormat::Gif,
                            "bmp" => ImageFormat::Bmp,
                            "ico" => ImageFormat::Ico,
                            "tiff" => ImageFormat::Tiff,
                            _ => ImageFormat::Png,
                        };
                        let image = Arc::new(Image::from_bytes(format, bytes));
                        if this
                            .image
                            .as_ref()
                            .is_some_and(|old| old.id() == image.id())
                        {
                            return;
                        }
                        this.media = Some(cx.new(|cx| {
                            media::MediaPreview::image(
                                this.path.clone(),
                                image.clone(),
                                width,
                                height,
                                byte_size,
                                file_format,
                                cx,
                            )
                        }));
                        this.image = Some(image);
                        this.dirty = false;
                        this.disk_changed = false;
                        cx.emit(FileEvent::Dirty);
                        this.document = None;
                        this.unsupported = None;
                        this.error = None;
                    }
                    Ok(Document::Video {
                        size,
                        modified,
                        source,
                    }) => {
                        this.pending_change_jump = None;
                        if this.dirty && !force {
                            this.disk_changed = true;
                            cx.notify();
                            return;
                        }
                        let same = this
                            .media
                            .as_ref()
                            .is_some_and(|m| m.read(cx).same_video(size, modified));
                        if !same || force {
                            this.media = Some(cx.new(|cx| {
                                media::MediaPreview::video(
                                    this.path.clone(),
                                    size,
                                    modified,
                                    source,
                                    cx,
                                )
                            }));
                        }
                        if let Some(media) = &this.media {
                            media.update(cx, |m, _| m.set_visible(this.visible));
                            this.media_events =
                                Some(cx.subscribe(media, |this, _, _: &media::MediaEvent, cx| {
                                    this.load(true, cx)
                                }));
                        }
                        this.document = None;
                        this.image = None;
                        this.unsupported = None;
                        this.error = None;
                        this.dirty = false;
                        this.disk_changed = false;
                        cx.emit(FileEvent::Dirty);
                    }
                    Ok(Document::Unsupported(reason)) => {
                        this.pending_change_jump = None;
                        if this.dirty && !force {
                            this.disk_changed = true;
                            cx.notify();
                            return;
                        }
                        this.media = None;
                        this.unsupported = Some(reason);
                        this.disk_changed = false;
                        this.document = None;
                        this.image = None;
                        this.error = None;
                        this.dirty = false;
                        cx.emit(FileEvent::Dirty);
                    }
                    Err(error) => {
                        this.pending_change_jump = None;
                        this.error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    #[cfg(test)]
    pub(crate) fn error_text(&self) -> Option<&str> {
        self.error.as_deref()
    }
    /// A message above the text that goes away by itself, such as why a
    /// rename could not be done.
    fn show_notice(&mut self, message: String, cx: &mut Context<Self>) {
        self.error = Some(message.clone());
        self.notice = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(6)).await;
            let _ = this.update(cx, |this, cx| {
                if this.error.as_deref() == Some(message.as_str()) {
                    this.error = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }
    fn edited(&mut self, cx: &mut Context<Self>) {
        self.code_menu = None;
        let select = std::mem::take(&mut self.select_after_edit);
        let Some(doc) = &self.document else { return };
        let dirty = self.input.read(cx).content.as_ref() != doc.text;
        if self.dirty != dirty {
            self.dirty = dirty;
            cx.emit(FileEvent::Dirty);
        }
        self.schedule_analysis(cx);
        self.schedule_autosave(cx);
        self.schedule_document_sync(cx);
        if self.dirty {
            self.input
                .update(cx, |input, cx| input.schedule_completion(false, cx));
        }
        if self.search_open {
            let current = self.input.read(cx).content.clone();
            let mapped = map_offset(self.match_offset, &self.match_text, &current);
            self.set_match_anchor(mapped, current);
            self.find_matches(select, cx);
        } else {
            self.matches.clear();
            self.set_match_anchor(0, SharedString::default());
        }
        cx.notify();
    }
    fn refresh_git(&mut self, cx: &mut Context<Self>) {
        let cwd = PathBuf::from(&self.cwd);
        let Ok(relative) = PathBuf::from(&self.path)
            .strip_prefix(&cwd)
            .map(|p| p.to_string_lossy().into_owned())
        else {
            self.pending_change_jump = None;
            return;
        };
        let work = cx.background_executor().spawn(async move {
            let (diff, staged) = socode_core::scm::editor_file_diff(&cwd, &relative).ok()?;
            (!diff.binary && !diff.too_large).then(|| {
                (
                    diff.original.replace("\r\n", "\n").replace('\r', "\n"),
                    staged,
                    if diff.original.contains("\r\n") {
                        "\r\n"
                    } else if diff.original.contains('\r') {
                        "\r"
                    } else {
                        "\n"
                    },
                )
            })
        });
        self.git_task = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.git_task = None;
                let original = result.map(|(original, staged, line_ending)| {
                    this.git_staged = staged;
                    this.git_line_ending = line_ending;
                    original
                });
                if let Some(pending) = &mut this.pending_change_jump {
                    pending.wait_git = false;
                }
                if this.git_original != original {
                    this.git_original = original;
                    if this.document.is_some() {
                        this.schedule_analysis(cx);
                    }
                }
                this.try_finish_change_jump(cx);
            });
        }));
    }
    fn schedule_analysis(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).content.clone();
        let original = self.git_original.clone();
        let path = self.path.clone();
        let syntax = crate::editor_syntax::supports(&path).then(|| self.syntax.clone());
        self.analysis = Some(cx.spawn(async move |this, cx| {
            // An incremental parse costs about a frame, so native analysis
            // runs per edit. The QuickJS fallback reparses everything, so it
            // waits for a pause in typing.
            if syntax.is_none() {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
            }
            let source = text.clone();
            let base = original.clone();
            let work = cx.background_executor().spawn(async move {
                match syntax {
                    Some(syntax) => {
                        let analysis =
                            crate::editor_syntax::analyze(&syntax, &path, &source, base.as_deref());
                        // The tree is parsed by now, so naming the symbols
                        // for the header's crumbs costs one more walk of it.
                        let outline =
                            crate::code_editor::symbols::outline_with(&syntax, &path, &source);
                        (analysis, outline)
                    }
                    None => (
                        crate::editor_analysis::analyze(&path, &source, base.as_deref()),
                        Vec::new(),
                    ),
                }
            });
            let (result, outline) = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.input.read(cx).content == text && this.git_original == original {
                    this.analysis = None;
                    let outline = Arc::new(outline);
                    this.extensions.outline = outline.clone();
                    this.input
                        .update(cx, |input, cx| input.set_editor_outline(outline, cx));
                    match result {
                        Ok(analysis) => {
                            this.input
                                .update(cx, |input, cx| input.set_editor_analysis(analysis, cx));
                            this.try_finish_change_jump(cx);
                        }
                        Err(error) => {
                            eprintln!("monocode: editor analysis failed: {error}");
                            this.pending_change_jump = None;
                        }
                    }
                }
            });
        }));
    }
    fn toggle_word_wrap(&mut self, cx: &mut Context<Self>) {
        let wrap = !self.input.read(cx).word_wrap();
        self.input
            .update(cx, |input, cx| input.set_word_wrap(wrap, cx));
        cx.emit(FileEvent::WordWrap(wrap));
        cx.notify();
    }
    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        self.autosave = None;
        if !self.dirty
            || self.disk_changed
            || !cx
                .try_global::<crate::settings::Preferences>()
                .is_some_and(|p| p.autosave)
        {
            return;
        }
        self.autosave = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let _ = this.update(cx, |this, cx| {
                if this.dirty
                    && !this.disk_changed
                    && cx
                        .try_global::<crate::settings::Preferences>()
                        .is_some_and(|p| p.autosave)
                {
                    if this.input.read(cx).is_composing() || this.saving {
                        this.schedule_autosave(cx);
                    } else {
                        this.save(cx);
                    }
                }
            });
        }));
    }
    fn format_document(&mut self, cx: &mut Context<Self>) {
        if self.document.is_none() || self.saving || self.input.read(cx).is_composing() {
            return;
        }
        let source = self.input.read(cx).content.clone();
        let at = self.input.read(cx).selection_range().end;
        let path = self.path.clone();
        self.formatting = Some(cx.spawn(async move |this, cx| {
            let text = source.clone();
            let result = cx
                .background_executor()
                .spawn(async move { crate::editor_analysis::format(&path, &text, at) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.input.read(cx).content == source
                    && !this.input.read(cx).is_composing()
                    && let Ok(Some(result)) = result
                    && result.formatted != source.as_ref()
                {
                    this.input.update(cx, |input, cx| {
                        input.replace_bytes(0..source.len(), &result.formatted, result.cursor, cx)
                    });
                }
            });
        }));
    }
    pub(crate) fn save(&mut self, cx: &mut Context<Self>) {
        // A plugin editor hands over its pending edits first.
        if !self.saving
            && let Some(flushed) = self.flush_plugin_editor(cx)
        {
            cx.spawn(async move |this, cx| {
                flushed.await;
                let _ = this.update(cx, |this, cx| this.save_now(cx));
            })
            .detach();
            return;
        }
        self.save_now(cx);
    }
    fn save_now(&mut self, cx: &mut Context<Self>) {
        if self.holds_bytes() {
            self.save_plugin_bytes(cx);
            return;
        }
        if self.saving || self.input.read(cx).is_composing() || self.document.is_none() {
            return;
        }
        let source = self.input.read(cx).content.clone();
        let at = self.input.read(cx).selection_range().end;
        let path = self.path.clone();
        let format = cx
            .try_global::<crate::settings::Preferences>()
            .is_none_or(|p| p.format_on_save);
        self.saving = true;
        self.error = None;
        cx.spawn(async move |this, cx| {
            if format {
                let text = source.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { crate::editor_analysis::format(&path, &text, at) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.input.read(cx).content == source
                        && !this.input.read(cx).is_composing()
                        && let Ok(Some(result)) = result
                        && result.formatted != source.as_ref()
                    {
                        this.input.update(cx, |input, cx| {
                            input.replace_bytes(
                                0..source.len(),
                                &result.formatted,
                                result.cursor,
                                cx,
                            )
                        });
                    }
                });
            }
            let Ok(Some((path, doc, saved))) = this.update(cx, |this, cx| {
                if this.input.read(cx).is_composing() {
                    this.saving = false;
                    this.schedule_autosave(cx);
                    cx.emit(FileEvent::SaveFailed);
                    return None;
                }
                Some((
                    PathBuf::from(&this.path),
                    this.document.clone()?,
                    this.input.read(cx).content.to_string(),
                ))
            }) else {
                return;
            };
            // Plugins' `editor.save.before`: a deny keeps the file as it is
            // on disk; a changed text is written and shown in the editor.
            let mut saved = saved;
            if socode_core::plugin_hooks::subscribed(
                socode_core::plugins::socode_plugins::hooks::SAVE_BEFORE,
            ) {
                use socode_core::plugins::socode_plugins::hooks::{Decision, SAVE_BEFORE};
                let name = path.to_string_lossy().into_owned();
                let payload = serde_json::json!({
                    "path": name,
                    "language": crate::editor_syntax::language_id(&name),
                    "text": saved.clone(),
                });
                let decision = cx
                    .background_executor()
                    .spawn(async move { socode_core::plugin_hooks::run(SAVE_BEFORE, payload) })
                    .await;
                match decision {
                    Decision::Deny { by, reason } => {
                        let _ = this.update(cx, |this, cx| {
                            this.saving = false;
                            cx.emit(FileEvent::SaveFailed);
                            crate::plugin_workers::hook_denied(&by, "saving", &reason, cx);
                            cx.notify();
                        });
                        return;
                    }
                    Decision::Continue { payload, changed } => {
                        if let Some(text) =
                            payload["text"].as_str().filter(|t| changed && *t != saved)
                        {
                            let text = text.to_owned();
                            let _ = this.update(cx, |this, cx| {
                                if this.input.read(cx).content == saved {
                                    let at = this.input.read(cx).selection_range().end;
                                    this.input.update(cx, |input, cx| {
                                        input.replace_bytes(0..saved.len(), &text, at, cx)
                                    });
                                }
                            });
                            saved = text;
                        }
                    }
                }
            }
            let text = saved.clone();
            let result = cx
                .background_executor()
                .spawn(async move { document::save_document(&path, &doc, &text) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                match result {
                    Ok(disk) => {
                        if let Some(doc) = &mut this.document {
                            doc.disk = disk;
                            doc.text = saved;
                        }
                        this.disk_changed = false;
                        this.edited(cx);
                        this.git.update(cx, |git, cx| git.changed(cx));
                        cx.emit(FileEvent::Saved);
                        this.document_saved(cx);
                    }
                    Err(error) => {
                        this.error = Some(error);
                        cx.emit(FileEvent::SaveFailed);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.dirty {
            self.load(true, cx);
            return;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            "Discard your edits and reload this file?",
            None,
            &["Reload", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if matches!(answer.await, Ok(0)) {
                let _ = this.update(cx, |this, cx| this.load(true, cx));
            }
        })
        .detach();
    }
    /// A file a browser shows as a page: HTML, or an SVG.
    fn opens_in_browser(&self) -> bool {
        PathBuf::from(&self.path)
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| {
                ["html", "htm", "xhtml", "xht", "shtml", "svg"]
                    .iter()
                    .any(|known| ext.eq_ignore_ascii_case(known))
            })
    }
    /// Opens the file in Monocode's browser, saving it first when it has
    /// unsaved changes so the page shows them.
    fn open_in_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.path.clone();
        if !self.dirty && !self.saving {
            crate::shell::browser_links::open_file_page(&path, window, cx);
            return;
        }
        self.save(cx);
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            // A save takes a moment; one that hangs still opens the page.
            for _ in 0..100 {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(30))
                    .await;
                match this.update(cx, |this, _| this.saving) {
                    Ok(true) => continue,
                    Ok(false) => break,
                    Err(_) => return,
                }
            }
            let _ = cx.update_window(handle, |_, window, cx| {
                crate::shell::browser_links::open_file_page(&path, window, cx)
            });
        })
        .detach();
    }
    fn is_svg(&self) -> bool {
        PathBuf::from(&self.path)
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("svg"))
    }
    fn update_preview(&mut self, cx: &mut Context<Self>) {
        if self.preview && self.is_svg() {
            let bytes = self.input.read(cx).content.as_bytes().to_vec();
            let renderer = cx.svg_renderer();
            let work = cx.background_executor().spawn(async move {
                Image::from_bytes(ImageFormat::Svg, bytes)
                    .to_image_data(renderer)
                    .ok()
            });
            self.svg_render = Some(cx.spawn(async move |this, cx| {
                let image = work.await;
                let _ = this.update(cx, |this, cx| {
                    this.svg_failed = image.is_none();
                    if let Some(old) = std::mem::replace(&mut this.svg_preview, image) {
                        cx.drop_image(old, None);
                    }
                    cx.notify();
                });
            }));
        }
        if self.preview && self.is_markdown() {
            let text = self.input.read(cx).content.clone();
            if self.markdown.is_none() || self.markdown_source != text {
                self.markdown_source = text.clone();
                let base = PathBuf::from(&self.path)
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned());
                self.markdown = Some(cx.new(|cx| {
                    let mut view = TranscriptView::document(text.to_string(), cx);
                    view.file_link_base = base;
                    view
                }));
            }
        }
    }
    fn toggle_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.code_menu = None;
        self.preview = !self.preview;
        if cx.has_global::<crate::settings::Preferences>() {
            cx.update_global::<crate::settings::Preferences, _>(|prefs, _| {
                prefs.file_view_mode = if self.preview { "preview" } else { "source" }.into();
            });
        }
        self.update_preview(cx);
        window.focus(&self.focus_handle(cx), cx);
        cx.notify();
    }
    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.is_none() {
            return;
        }
        self.preview = false;
        if !self.search_open {
            let input = self.input.read(cx);
            let selected = input.content[input.selection_range()].to_owned();
            if !selected.is_empty() && !selected.contains('\n') {
                self.search.update(cx, |i, cx| i.set_text(selected, cx));
            }
        }
        // Opened again, the query that was left is searched for again and
        // selected, so typing replaces it.
        let reopened = !self.search_open;
        self.search_open = true;
        let query = self.search.read(cx).content.len();
        if query > 0 {
            if reopened {
                self.find_matches(true, cx);
            }
            self.search
                .update(cx, |field, cx| field.select_range(0..query, cx));
        }
        window.focus(&self.search.focus_handle(cx), cx);
        cx.notify();
    }
    fn set_match_anchor(&mut self, offset: usize, text: SharedString) {
        self.match_offset = offset;
        self.match_text = text;
    }
    fn find_matches(&mut self, select: bool, cx: &mut Context<Self>) {
        let source = self.input.read(cx).content.clone();
        let query = self.search.read(cx).content.clone();
        let replacement = self.replacement.read(cx).content.clone();
        let (case, word, regex) = (self.match_case, self.whole_word, self.regex);
        let previous = self.match_offset;
        self.matches.clear();
        if query.is_empty() {
            self.search_task = None;
            self.match_index = 0;
            self.set_match_anchor(0, source);
            self.search_display = SearchDisplay::default();
            self.input
                .update(cx, |i, cx| i.set_search_matches(Vec::new(), cx));
            cx.notify();
            return;
        }
        self.search_task = Some(cx.spawn(async move |this, cx| {
            let text = source.clone();
            let search_query = query.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    crate::editor_analysis::search(
                        &text,
                        &search_query,
                        &replacement,
                        case,
                        word,
                        regex,
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.input.read(cx).content != source || this.search.read(cx).content != query {
                    return;
                }
                let invalid = match result {
                    Ok(result) => {
                        this.matches = result.matches;
                        result.invalid
                    }
                    Err(_) => {
                        this.matches.clear();
                        true
                    }
                };
                this.match_index = this
                    .matches
                    .iter()
                    .position(|m| m.from >= previous)
                    .unwrap_or(0);
                let offset = this.matches.get(this.match_index).map_or(0, |m| m.from);
                this.set_match_anchor(offset, source);
                this.search_display = SearchDisplay {
                    count: this.matches.len(),
                    index: this.match_index,
                    empty: !invalid && this.matches.is_empty(),
                    invalid,
                };
                let ranges = this.matches.iter().map(|m| m.from..m.to).collect();
                this.input
                    .update(cx, |i, cx| i.set_search_matches(ranges, cx));
                if select && let Some(m) = this.matches.get(this.match_index) {
                    this.input
                        .update(cx, |i, cx| i.select_range(m.from..m.to, cx));
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn step_match(&mut self, backwards: bool, cx: &mut Context<Self>) {
        if self.matches.is_empty() {
            return;
        }
        self.match_index = (self.match_index as isize + if backwards { -1 } else { 1 })
            .rem_euclid(self.matches.len() as isize) as usize;
        let (from, to) = {
            let m = &self.matches[self.match_index];
            (m.from, m.to)
        };
        let text = self.input.read(cx).content.clone();
        self.set_match_anchor(from, text);
        self.search_display.index = self.match_index;
        self.input.update(cx, |i, cx| i.select_range(from..to, cx));
        cx.notify();
    }
    fn replace_matches(&mut self, all: bool, cx: &mut Context<Self>) {
        if self.input.read(cx).is_composing() || self.matches.is_empty() {
            return;
        }
        let mut text = self.input.read(cx).content.to_string();
        let cursor = if all {
            for m in self.matches.iter().rev() {
                text.replace_range(m.from..m.to, &m.insert);
            }
            0
        } else {
            let m = &self.matches[self.match_index];
            text.replace_range(m.from..m.to, &m.insert);
            m.from + m.insert.len()
        };
        if !all {
            self.select_after_edit = true;
        }
        self.input.update(cx, |i, cx| {
            i.replace_bytes(0..i.content.len(), &text, cursor, cx)
        });
        if !all {
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = this.update(cx, |this, _| this.select_after_edit = false);
            });
        }
    }
    fn go_to_change(&mut self, index: usize, cx: &mut Context<Self>) {
        let len = self.input.read(cx).editor_analysis().changes.len();
        if len == 0 {
            return;
        }
        self.change_index = index.min(len - 1);
        self.preview = false;
        self.input
            .update(cx, |i, cx| i.reveal_change(self.change_index, cx));
        cx.notify();
    }
    fn step_change(&mut self, backwards: bool, cx: &mut Context<Self>) {
        self.pending_change_jump = None;
        let len = self.input.read(cx).editor_analysis().changes.len();
        if len == 0 {
            return;
        }
        let next = if backwards {
            self.change_index.saturating_sub(1)
        } else {
            (self.change_index + 1).min(len - 1)
        };
        self.go_to_change(next, cx);
    }
    fn revert_all_changes(&mut self, cx: &mut Context<Self>) {
        if !self.git_state(cx).tracked {
            return;
        }
        let Some(original) = self.git_original.clone() else {
            return;
        };
        let (source_len, first_change) = {
            let input = self.input.read(cx);
            if input.is_composing()
                || input.editing_caps().read_only
                || input.content.as_ref() == original
            {
                return;
            }
            let Some(first) = input.editor_analysis().changes.first() else {
                return;
            };
            (input.content.len(), first.from)
        };
        let mut cursor = first_change.min(original.len());
        while !original.is_char_boundary(cursor) {
            cursor -= 1;
        }
        self.change_index = 0;
        self.input.update(cx, |input, cx| {
            input.replace_bytes(0..source_len, &original, cursor, cx);
            let row = input.cursor_location().0.saturating_sub(1);
            input.reveal_row(row, cx);
        });
        cx.notify();
    }
    fn open_go_to_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.is_none() {
            return;
        }
        self.preview = false;
        // Starts from where the caret is, selected so typing replaces it.
        let (line, column) = self.input.read(cx).cursor_location();
        self.goto.update(cx, |field, cx| {
            let text = format!("{line}:{column}");
            let len = text.len();
            field.set_text(text, cx);
            field.select_range(0..len, cx);
        });
        self.goto_open = true;
        window.focus(&self.goto.focus_handle(cx), cx);
        cx.notify();
    }
    /// Enter in the Go to Line field: jumps, as a move Back returns from.
    fn go_to_line(&mut self, cx: &mut Context<Self>) {
        let query = self.goto.read(cx).content.clone();
        let target = crate::code_editor::motion::line_target(&self.input.read(cx).content, &query);
        if let Some(offset) = target {
            self.goto_open = false;
            self.input.update(cx, |input, cx| {
                input.jump_to_offset(offset, cx);
                let row = input.cursor_location().0 - 1;
                input.reveal_row(row, cx);
            });
            self.refocus_editor = true;
            cx.notify();
        }
    }
    fn dismiss_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.goto_open {
            self.goto_open = false;
            window.focus(&self.input.focus_handle(cx), cx);
            cx.notify();
        } else if self.search_open {
            self.search_open = false;
            self.search_task = None;
            self.search_display = SearchDisplay::default();
            self.input
                .update(cx, |i, cx| i.set_search_matches(Vec::new(), cx));
            window.focus(&self.input.focus_handle(cx), cx);
            cx.notify();
        } else {
            cx.propagate();
        }
    }
}
impl gpui::Render for FileEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.refocus_editor) {
            window.focus(&self.input.focus_handle(cx), cx);
        }
        let ready = self.document.is_some() || self.holds_bytes();
        let controls = ready.then(|| {
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_1p5()
                .when(!self.preview && !self.shows_plugin_editor(), |d| {
                    d.child(self.word_wrap_control(cx))
                })
                .when(
                    (self.is_markdown() || self.is_svg()) && !self.has_plugin_editor(),
                    |d| d.child(self.view_mode_control(cx)),
                )
                .children(self.plugin_mode_control(cx))
                .when(self.opens_in_browser(), |d| {
                    d.child(self.open_in_browser_control(cx))
                })
                .children(self.plugin_toolbar_buttons(cx))
                .into_any_element()
        });
        let code_menu = self.code_menu_popover(cx);
        let header_parts = self.header_parts(cx);
        let header_menu = self.header_menu(cx);
        self.input.update(cx, |i, _| {
            i.set_editor_diff(self.show_diff, !self.git_staged)
        });
        if ((!ready || self.preview) && self.input.focus_handle(cx).is_focused(window))
            || (!self.search_open
                && (self.search.focus_handle(cx).is_focused(window)
                    || self.replacement.focus_handle(cx).is_focused(window)))
        {
            window.focus(&self.focus, cx);
        }
        if ready && !self.preview && !self.shows_plugin_editor() && self.focus.is_focused(window) {
            window.focus(&self.input.focus_handle(cx), cx);
        }
        self.report_caret(window, cx);
        let preview_image: Option<ImageSource> = match &self.image {
            Some(image) => Some(image.clone().into()),
            None if self.preview && self.svg_failed => {
                Some(ImageSource::Custom(Arc::new(|_, _| {
                    Some(Err(ImageCacheError::Asset("Invalid SVG".into())))
                })))
            }
            None if self.preview => self.svg_preview.clone().map(ImageSource::Render),
            None => None,
        };
        self.sync_plugin_theme_if_changed();
        let plugin_body = (ready && self.shows_plugin_editor())
            .then(|| self.plugin_editor_body(cx))
            .flatten();
        let body: AnyElement = if let Some(media) = &self.media {
            media.clone().into_any_element()
        } else if let Some(image) = preview_image {
            div()
                .size_full()
                .p_4()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    img(image)
                        .size_full()
                        .object_fit(ObjectFit::Contain)
                        .with_fallback(|| {
                            div()
                                .text_size(px(12.))
                                .text_color(content(0.5))
                                .child("Couldn’t decode this image")
                                .into_any_element()
                        }),
                )
                .into_any_element()
        } else if let Some(body) = plugin_body {
            body
        } else if ready {
            if self.preview {
                self.markdown
                    .clone()
                    .map(|m| m.into_any_element())
                    .unwrap_or_else(|| div().into_any_element())
            } else {
                self.input.clone().into_any_element()
            }
        } else {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .p_6()
                .text_size(px(12.))
                .text_color(content(0.5))
                .child(
                    self.unsupported
                        .clone()
                        .or(self.error.clone())
                        .unwrap_or_else(|| "Opening file…".into()),
                )
                .when(!self.loading, |d| {
                    d.child(
                        div()
                            .id("open-file-externally")
                            .role(Role::Button)
                            .aria_label("Open externally")
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .hover(|s| s.bg(content(0.1)))
                            .child("Open externally")
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.open_url(&format!(
                                    "file://{}",
                                    this.path
                                        .replace('%', "%25")
                                        .replace(' ', "%20")
                                        .replace('#', "%23")
                                        .replace('?', "%3F")
                                ))
                            })),
                    )
                })
                .when(!self.loading, |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("retry-file")
                                    .role(Role::Button)
                                    .aria_label("Retry")
                                    .px_3()
                                    .py_1()
                                    .rounded_md()
                                    .bg(content(0.1))
                                    .child("Retry")
                                    .on_click(cx.listener(|this, _, _, cx| this.load(true, cx))),
                            )
                            .child(
                                div()
                                    .id("reveal-file")
                                    .role(Role::Button)
                                    .aria_label("Reveal")
                                    .px_3()
                                    .py_1()
                                    .rounded_md()
                                    .bg(content(0.1))
                                    .child("Reveal")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let path = PathBuf::from(&this.path);
                                        cx.background_executor()
                                            .spawn(async move {
                                                let _ = socode_core::files::reveal_path(&path);
                                            })
                                            .detach();
                                    })),
                            )
                            .child(
                                div()
                                    .id("copy-file-path")
                                    .role(Role::Button)
                                    .aria_label("Copy path")
                                    .px_3()
                                    .py_1()
                                    .rounded_md()
                                    .bg(content(0.1))
                                    .child("Copy path")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            this.path.clone(),
                                        ))
                                    })),
                            ),
                    )
                })
                .into_any_element()
        };
        div()
            .id("file-editor")
            .relative()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .key_context("FileEditor")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, w, cx| {
                if this.search_open
                    && event.keystroke.key == "enter"
                    && event.keystroke.modifiers.shift
                    && this.search.focus_handle(cx).is_focused(w)
                {
                    this.step_match(true, cx);
                    cx.stop_propagation();
                    return;
                }
                if let Some(media) = &this.media {
                    media.update(cx, |m, cx| m.zoom_key(event, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &Save, _, cx| this.save(cx)))
            .on_action(cx.listener(|this, _: &ToggleWordWrap, _, cx| this.toggle_word_wrap(cx)))
            .on_action(cx.listener(|this, _: &ReloadFile, w, cx| this.reload(w, cx)))
            .on_action(cx.listener(|this, _: &Find, w, cx| this.open_search(w, cx)))
            .on_action(cx.listener(|this, _: &GoToLine, w, cx| this.open_go_to_line(w, cx)))
            .on_action(cx.listener(|this, _: &Replace, w, cx| {
                this.open_search(w, cx);
                w.focus(&this.replacement.focus_handle(cx), cx);
            }))
            .on_action(cx.listener(|this, _: &Format, _, cx| this.format_document(cx)))
            .on_action(cx.listener(|this, _: &MatchCase, _, cx| {
                if this.search_open {
                    this.match_case = !this.match_case;
                    this.find_matches(true, cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &WholeWord, _, cx| {
                if this.search_open {
                    this.whole_word = !this.whole_word;
                    this.find_matches(true, cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &Regex, _, cx| {
                if this.search_open {
                    this.regex = !this.regex;
                    this.find_matches(true, cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &PreviousChange, _, cx| this.step_change(true, cx)))
            .on_action(cx.listener(|this, _: &NextChange, _, cx| this.step_change(false, cx)))
            .on_action(cx.listener(|this, _: &RevertAllChanges, _, cx| this.revert_all_changes(cx)))
            .on_action(cx.listener(|this, _: &FindNext, _, cx| this.step_match(false, cx)))
            .on_action(cx.listener(|this, _: &FindPrevious, _, cx| this.step_match(true, cx)))
            .on_action(cx.listener(|this, _: &DismissSearch, w, cx| this.dismiss_search(w, cx)))
            .on_action(
                cx.listener(|this, _: &NavigateBack, w, cx| this.navigate_history(true, w, cx)),
            )
            .on_action(cx.listener(Self::run_file))
            .on_action(cx.listener(Self::debug_file))
            .on_action(cx.listener(Self::run_at_caret))
            .on_action(cx.listener(Self::debug_at_caret))
            .on_action(cx.listener(Self::execute_sql))
            .on_action(cx.listener(Self::explain_sql))
            .on_action(cx.listener(Self::toggle_blame))
            .on_action(cx.listener(Self::show_line_history))
            .on_action(cx.listener(Self::open_on_remote))
            .on_action(cx.listener(Self::compare_with_clipboard))
            .on_action(
                cx.listener(|this, _: &NavigateForward, w, cx| this.navigate_history(false, w, cx)),
            )
            .child(self.path_header(controls, header_parts, cx))
            .when(self.show_diff && ready && !self.preview, |d| {
                d.child(self.diff_toolbar(cx))
            })
            .when(self.search_open, |d| d.child(self.search_panel(cx)))
            .when(self.goto_open, |d| d.child(self.go_to_line_panel(cx)))
            .when_some(
                self.error.clone().filter(|_| ready).or_else(|| {
                    self.disk_changed
                        .then(|| "File changed on disk. Reload to use the new version.".into())
                }),
                |d, error| {
                    d.child(
                        div()
                            .px_3()
                            .py_2()
                            .text_size(px(12.))
                            .text_color(rgb(0xfbbf24))
                            .child(error),
                    )
                },
            )
            .child(div().flex_1().min_h_0().min_w_0().child(body))
            .when(ready && !self.preview, |d| d.child(self.status_footer(cx)))
            .children(code_menu)
            .children(header_menu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        Bounds, EntityInputHandler, TestAppContext, VisualTestContext, WindowBounds, WindowOptions,
        point, size,
    };
    #[gpui::test]
    fn file_overview_tracks_unsaved_syntax_and_staged_or_unstaged_git_baselines(
        cx: &mut TestAppContext,
    ) {
        let root =
            std::env::temp_dir().join(format!("monocode-file-overview-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let git = |args: &[&str]| {
            let result = std::process::Command::new("git")
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.com",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .current_dir(&root)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        };
        git(&["init"]);
        let path = root.join("sample.js");
        let base = "const value = 1;\n";
        std::fs::write(&path, base).unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "base"]);
        let changed = "const value = ;\n";
        std::fs::write(&path, changed).unwrap();
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| {
                let project = cx.new(|cx| ProjectGit::new(root.to_string_lossy().into_owned(), cx));
                cx.new(|cx| FileEditor::new(path.to_string_lossy().into_owned(), project, cx))
            })
            .unwrap()
        });
        window
            .update(cx, |view, _, cx| view.set_visible(true, cx))
            .unwrap();
        let finish_analysis = |cx: &mut TestAppContext| {
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_millis(200));
            cx.run_until_parked();
        };
        finish_analysis(cx);
        window
            .update(cx, |view, w, cx| {
                assert_eq!(view.git_original.as_deref(), Some(base));
                let input = view.input.read(cx);
                assert_eq!(input.editor_analysis().changes.len(), 1);
                assert!(!input.editor_analysis().diagnostics.is_empty());
                view.input.update(cx, |input, cx| {
                    input.select_range(0..input.content.len(), cx);
                    input.replace_text_in_range(None, base, w, cx);
                });
            })
            .unwrap();
        finish_analysis(cx);
        window
            .update(cx, |view, _, cx| {
                assert!(view.dirty);
                assert!(view.input.read(cx).editor_analysis().changes.is_empty());
                assert!(view.input.read(cx).editor_analysis().diagnostics.is_empty());
            })
            .unwrap();
        git(&["add", "."]);
        cx.executor().advance_clock(FILE_POLL);
        finish_analysis(cx);
        window
            .update(cx, |view, _, _| {
                assert!(!view.git_staged, "an unchanged file skips the Git poll");
            })
            .unwrap();
        window
            .update(cx, |view, _, cx| {
                view.git.update(cx, |_, cx| cx.emit(GitChanged));
            })
            .unwrap();
        finish_analysis(cx);
        window
            .update(cx, |view, _, _| {
                assert!(view.git_staged);
                assert_eq!(
                    view.git_original.as_deref(),
                    Some(base),
                    "staged-only changes compare to HEAD"
                )
            })
            .unwrap();
        std::fs::write(&path, "const value = 2;\n").unwrap();
        cx.executor().advance_clock(FILE_POLL);
        finish_analysis(cx);
        window
            .update(cx, |view, _, cx| {
                assert_eq!(
                    view.git_original.as_deref(),
                    Some(changed),
                    "mixed staged/unstaged changes compare to the index"
                );
                assert_eq!(view.input.read(cx).editor_analysis().changes.len(), 1);
                assert!(!view.git_staged);
            })
            .unwrap();
        // Nothing watches this checkout, so with the app in front the check
        // of the file reads its Git state too.
        window.update(cx, |_, w, _| w.activate_window()).unwrap();
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.active_window().is_some()));
        git(&["add", "."]);
        cx.executor().advance_clock(FILE_POLL);
        finish_analysis(cx);
        window
            .update(cx, |view, _, _| assert!(view.git_staged))
            .unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn file_links_resolve_relative_paths_and_line_locations() {
        assert_eq!(
            file_location("src/../main.rs:12:4", "/project"),
            ("/project/main.rs".into(), Some((12, 4)))
        );
        assert_eq!(
            file_location("file:///project/my%20file.rs#L3", "/elsewhere"),
            ("/project/my file.rs".into(), Some((3, 1)))
        );
        assert_eq!(
            file_location("./README.md", "/project"),
            ("/project/README.md".into(), None)
        );
        assert_eq!(
            file_location("/tmp/a.rs:0", "/project"),
            ("/tmp/a.rs".into(), Some((1, 1)))
        );
    }

    #[gpui::test]
    fn remembered_preview_mode_keeps_focus_and_find_switches_to_source(cx: &mut TestAppContext) {
        for (extension, source_mode) in [("md", false), ("svg", false), ("md", true), ("svg", true)]
        {
            let path = std::env::temp_dir().join(format!(
                "monocode-preview-focus-{}.{extension}",
                std::process::id()
            ));
            std::fs::write(
                &path,
                if extension == "md" {
                    "# Preview\n"
                } else {
                    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"/>"
                },
            )
            .unwrap();
            let file = path.to_string_lossy().into_owned();
            let window = cx.update(|cx| {
                let prefs = crate::settings::Preferences {
                    file_view_mode: if source_mode { "source" } else { "preview" }.into(),
                    ..Default::default()
                };
                cx.set_global(prefs);
                input::bind(cx);
                bind(cx);
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.), px(0.)),
                            size(px(600.), px(400.)),
                        ))),
                        ..Default::default()
                    },
                    |w, cx| {
                        let git = cx.new(|cx| ProjectGit::new("/tmp".into(), cx));
                        let view = cx.new(|cx| FileEditor::new(file, git, cx));
                        w.focus(&view.focus_handle(cx), cx);
                        view
                    },
                )
                .unwrap()
            });
            let cx = &mut VisualTestContext::from_window(window.into(), cx);
            cx.run_until_parked();
            window
                .update(cx, |e, w, cx| {
                    assert_eq!(e.preview, !source_mode);
                    assert!(e.focus.contains_focused(w, cx));
                    assert_eq!(e.input.focus_handle(cx).is_focused(w), source_mode);
                })
                .unwrap();
            let m = if cfg!(target_os = "macos") {
                "cmd"
            } else {
                "ctrl"
            };
            cx.simulate_keystrokes(&format!("{m}-f"));
            cx.run_until_parked();
            window
                .update(cx, |e, w, cx| {
                    assert!(e.search_open);
                    assert!(!e.preview);
                    assert!(e.search.focus_handle(cx).is_focused(w));
                })
                .unwrap();
            std::fs::remove_file(path).unwrap();
        }
    }

    #[gpui::test]
    fn find_and_replace_are_one_bar_that_keeps_the_keyboard(cx: &mut TestAppContext) {
        let path = std::env::temp_dir().join(format!("monocode-find-{}.py", std::process::id()));
        std::fs::write(&path, "price = '$5'\ntotal = price\n").unwrap();
        let file = path.to_string_lossy().into_owned();
        let window = cx.update(|cx| {
            input::bind(cx);
            bind(cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(600.), px(400.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| {
                    let git = cx.new(|cx| {
                        ProjectGit::new(std::env::temp_dir().to_string_lossy().into_owned(), cx)
                    });
                    cx.new(|cx| FileEditor::new(file, git, cx))
                },
            )
            .unwrap()
        });
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let m = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        window
            .update(cx, |e, w, cx| w.focus(&e.input.focus_handle(cx), cx))
            .unwrap();
        cx.simulate_keystrokes(&format!("{m}-f"));
        cx.run_until_parked();
        // Find opens the replace row with it.
        assert!(cx.debug_bounds("replace-with").is_some());
        cx.simulate_input("$");
        cx.run_until_parked();
        let state = |cx: &mut VisualTestContext| {
            window
                .update(cx, |e, w, cx| {
                    let (_, query, matches, find, editor) = e.find_state(w, cx);
                    let replace = e.replacement.focus_handle(cx).is_focused(w);
                    (query, matches, find, replace, editor, e.regex)
                })
                .unwrap()
        };
        assert_eq!(state(cx), ("$".into(), 1, true, false, false, false));
        // The regular expression button, pressed with the mouse: the find
        // field keeps the keyboard, and typing goes on in it.
        let button = cx.debug_bounds("find-use-regex").unwrap().center();
        cx.simulate_click(button, gpui::Modifiers::default());
        cx.run_until_parked();
        assert_eq!(state(cx), ("$".into(), 0, true, false, false, true));
        cx.simulate_click(button, gpui::Modifiers::default());
        cx.simulate_input("5");
        cx.run_until_parked();
        assert_eq!(state(cx), ("$5".into(), 1, true, false, false, false));
        // A press anywhere in a field's box gives it the keyboard.
        let replace = cx.debug_bounds("replace-with").unwrap();
        cx.simulate_click(
            replace.origin + point(px(3.), px(3.)),
            gpui::Modifiers::default(),
        );
        cx.simulate_input("7");
        cx.run_until_parked();
        assert!(state(cx).3);
        let find = cx.debug_bounds("find-query").unwrap();
        cx.simulate_click(
            find.origin + point(px(3.), px(3.)),
            gpui::Modifiers::default(),
        );
        cx.run_until_parked();
        assert!(state(cx).2);
        // Closed and opened again, the query is still searched for.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(state(cx).4, "the editor has the keyboard back");
        cx.simulate_keystrokes(&format!("{m}-alt-f"));
        cx.run_until_parked();
        assert_eq!(state(cx), ("$5".into(), 1, false, true, false, false));
        std::fs::remove_file(path).unwrap();
    }

    fn open_find_test_window(
        cx: &mut TestAppContext,
        text: &str,
    ) -> (tempfile::TempDir, gpui::WindowHandle<FileEditor>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.py");
        std::fs::write(&path, text).unwrap();
        let file = path.to_string_lossy().into_owned();
        let root = dir.path().to_string_lossy().into_owned();
        let window = cx.update(|cx| {
            input::bind(cx);
            bind(cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(600.), px(400.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| {
                    let git = cx.new(|cx| ProjectGit::new(root, cx));
                    cx.new(|cx| FileEditor::new(file, git, cx))
                },
            )
            .unwrap()
        });
        (dir, window)
    }

    #[gpui::test]
    fn typing_with_find_open_keeps_the_caret_and_updates_matches(cx: &mut TestAppContext) {
        let original = "a = set()\nplain\nb = set()\nother\nc = set()\n";
        let (_dir, window) = open_find_test_window(cx, original);
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let m = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        window
            .update(cx, |e, w, cx| w.focus(&e.input.focus_handle(cx), cx))
            .unwrap();
        cx.simulate_keystrokes(&format!("{m}-f"));
        cx.simulate_input("set");
        cx.run_until_parked();
        let after_plain = "a = set()\nplain".len();
        window
            .update(cx, |e, w, cx| {
                assert_eq!(e.matches.len(), 3);
                e.input
                    .update(cx, |i, cx| i.select_range(after_plain..after_plain, cx));
                w.focus(&e.input.focus_handle(cx), cx);
            })
            .unwrap();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        window
            .update(cx, |e, w, cx| {
                let input = e.input.read(cx);
                assert_eq!(
                    input.content.as_ref(),
                    "a = set()\nplain\n\nb = set()\nother\nc = set()\n"
                );
                assert_eq!(
                    input.selection_range(),
                    (after_plain + 1)..(after_plain + 1)
                );
                assert_eq!(input.cursor_location(), (3, 1));
                assert!(e.input.focus_handle(cx).is_focused(w));
                assert_eq!(e.matches.len(), 3);
            })
            .unwrap();
        cx.simulate_input("x");
        cx.run_until_parked();
        window
            .update(cx, |e, w, cx| {
                let input = e.input.read(cx);
                assert_eq!(
                    input.content.as_ref(),
                    "a = set()\nplain\nx\nb = set()\nother\nc = set()\n"
                );
                assert_eq!(
                    input.selection_range(),
                    (after_plain + 2)..(after_plain + 2)
                );
                assert_eq!(input.cursor_location(), (3, 2));
                assert!(e.input.focus_handle(cx).is_focused(w));
                assert_eq!(e.matches.len(), 3);
            })
            .unwrap();
    }

    #[gpui::test]
    fn undo_redo_and_multiple_carets_keep_their_place_while_find_is_open(cx: &mut TestAppContext) {
        let original = "a = set()\nplain\nb = set()\nother\nc = set()\n";
        let (_dir, window) = open_find_test_window(cx, original);
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let m = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        window
            .update(cx, |e, w, cx| w.focus(&e.input.focus_handle(cx), cx))
            .unwrap();
        cx.simulate_keystrokes(&format!("{m}-f"));
        cx.simulate_input("set");
        cx.run_until_parked();
        let after_plain = "a = set()\nplain".len();
        window
            .update(cx, |e, w, cx| {
                e.input
                    .update(cx, |i, cx| i.select_range(after_plain..after_plain, cx));
                w.focus(&e.input.focus_handle(cx), cx);
            })
            .unwrap();
        cx.simulate_input("!");
        cx.run_until_parked();
        cx.simulate_keystrokes(&format!("{m}-z"));
        cx.run_until_parked();
        window
            .update(cx, |e, _, cx| {
                let input = e.input.read(cx);
                assert_eq!(input.content.as_ref(), original);
                assert_eq!(input.selection_range(), after_plain..after_plain);
                assert_eq!(e.matches.len(), 3);
            })
            .unwrap();
        cx.simulate_keystrokes(&format!("{m}-shift-z"));
        cx.run_until_parked();
        window
            .update(cx, |e, _, cx| {
                let input = e.input.read(cx);
                assert_eq!(
                    input.content.as_ref(),
                    "a = set()\nplain!\nb = set()\nother\nc = set()\n"
                );
                assert_eq!(
                    input.selection_range(),
                    (after_plain + 1)..(after_plain + 1)
                );
                assert_eq!(e.matches.len(), 3);
            })
            .unwrap();
        // Add a second caret on the line below and type twice: neither edit's
        // search collapses the extra caret.
        let plain_start = "a = set()\n".len();
        window
            .update(cx, |e, _, cx| {
                e.input
                    .update(cx, |i, cx| i.select_range(plain_start..plain_start, cx));
            })
            .unwrap();
        cx.simulate_keystrokes(input::caret_keys()[2]);
        cx.simulate_input("x");
        cx.run_until_parked();
        cx.simulate_input("y");
        cx.run_until_parked();
        window
            .update(cx, |e, _, cx| {
                let input = e.input.read(cx);
                assert_eq!(
                    input.content.as_ref(),
                    "a = set()\nxyplain!\nxyb = set()\nother\nc = set()\n"
                );
                let second_caret = "a = set()\nxyplain!\nxy".len();
                assert_eq!(input.selection_range(), second_caret..second_caret);
                assert_eq!(e.matches.len(), 3);
            })
            .unwrap();
        cx.simulate_keystrokes(&format!("{m}-z"));
        cx.run_until_parked();
        cx.simulate_input("z");
        cx.run_until_parked();
        window
            .update(cx, |e, _, cx| {
                let input = e.input.read(cx);
                assert_eq!(
                    input.content.as_ref(),
                    "a = set()\nzplain!\nzb = set()\nother\nc = set()\n"
                );
                assert_eq!(e.matches.len(), 3);
            })
            .unwrap();
    }

    #[gpui::test]
    fn replace_walks_matches_and_a_refused_replace_does_not_move_the_next_edit(
        cx: &mut TestAppContext,
    ) {
        let original = "a = set()\nplain\nb = set()\nother\nc = set()\n";
        let (_dir, window) = open_find_test_window(cx, original);
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let m = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        window
            .update(cx, |e, w, cx| w.focus(&e.input.focus_handle(cx), cx))
            .unwrap();
        cx.simulate_keystrokes(&format!("{m}-f"));
        cx.simulate_input("set");
        let replace = cx.debug_bounds("replace-with").unwrap();
        cx.simulate_click(
            replace.origin + point(px(3.), px(3.)),
            gpui::Modifiers::default(),
        );
        cx.simulate_input("get");
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        window
            .update(cx, |e, _, cx| {
                let input = e.input.read(cx);
                assert_eq!(
                    input.content.as_ref(),
                    "a = get()\nplain\nb = set()\nother\nc = set()\n"
                );
                let second = input.content.find("set").unwrap();
                assert_eq!(input.selection_range(), second..second + 3);
                assert_eq!(e.matches.len(), 2);
            })
            .unwrap();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        window
            .update(cx, |e, _, cx| {
                let input = e.input.read(cx);
                assert_eq!(
                    input.content.as_ref(),
                    "a = get()\nplain\nb = get()\nother\nc = set()\n"
                );
                let third = input.content.find("set").unwrap();
                assert_eq!(input.selection_range(), third..third + 3);
                assert_eq!(e.matches.len(), 1);
            })
            .unwrap();
        // A Replace refused by a read-only input must not leave the select
        // flag armed for the user's next edit.
        window
            .update(cx, |e, _, cx| {
                e.input.update(cx, |i, _| i.set_read_only(true));
            })
            .unwrap();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let after_plain = "a = get()\nplain".len();
        window
            .update(cx, |e, w, cx| {
                e.input.update(cx, |i, cx| {
                    i.set_read_only(false);
                    i.select_range(after_plain..after_plain, cx);
                });
                w.focus(&e.input.focus_handle(cx), cx);
            })
            .unwrap();
        cx.simulate_input("x");
        cx.run_until_parked();
        window
            .update(cx, |e, _, cx| {
                let input = e.input.read(cx);
                assert_eq!(
                    input.content.as_ref(),
                    "a = get()\nplainx\nb = get()\nother\nc = set()\n"
                );
                assert_eq!(
                    input.selection_range(),
                    (after_plain + 1)..(after_plain + 1)
                );
                assert_eq!(e.matches.len(), 1);
            })
            .unwrap();
    }

    #[gpui::test]
    fn query_changes_and_match_case_still_select_a_match(cx: &mut TestAppContext) {
        let original = "Alpha = 1\nalpha = 2\nbeta = 3\n";
        let (_dir, window) = open_find_test_window(cx, original);
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let m = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        window
            .update(cx, |e, w, cx| w.focus(&e.input.focus_handle(cx), cx))
            .unwrap();
        cx.simulate_keystrokes(&format!("{m}-f"));
        cx.simulate_input("alpha");
        cx.run_until_parked();
        let end = original.len() - 1;
        window
            .update(cx, |e, w, cx| {
                assert_eq!(e.matches.len(), 2);
                assert_eq!(e.input.read(cx).selection_range(), 0..5);
                e.input.update(cx, |i, cx| i.select_range(end..end, cx));
                w.focus(&e.input.focus_handle(cx), cx);
            })
            .unwrap();
        // Toggling Match Case selects the matching lowercase occurrence.
        cx.simulate_keystrokes("alt-c");
        cx.run_until_parked();
        let lower = original.find("alpha").unwrap();
        window
            .update(cx, |e, _, cx| {
                assert!(e.match_case);
                assert_eq!(e.matches.len(), 1);
                assert_eq!(e.input.read(cx).selection_range(), lower..lower + 5);
                e.input.update(cx, |i, cx| i.select_range(0..0, cx));
            })
            .unwrap();
        // Changing the query selects its match.
        let find = cx.debug_bounds("find-query").unwrap();
        cx.simulate_click(
            find.origin + point(px(3.), px(3.)),
            gpui::Modifiers::default(),
        );
        cx.simulate_keystrokes(&format!("{m}-a"));
        cx.simulate_input("beta");
        cx.run_until_parked();
        let beta = original.find("beta").unwrap();
        window
            .update(cx, |e, _, cx| {
                assert_eq!(e.matches.len(), 1);
                assert_eq!(e.input.read(cx).selection_range(), beta..beta + 4);
            })
            .unwrap();
    }

    #[gpui::test]
    fn consecutive_edits_before_search_answers_keep_the_current_match(cx: &mut TestAppContext) {
        let original = "a = set()\nplain\nb = set()\nother\nc = set()\n";
        let (_dir, window) = open_find_test_window(cx, original);
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let m = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        window
            .update(cx, |e, w, cx| w.focus(&e.input.focus_handle(cx), cx))
            .unwrap();
        cx.simulate_keystrokes(&format!("{m}-f"));
        cx.simulate_input("set");
        cx.run_until_parked();
        // Move to the third match before editing twice in a row.
        cx.simulate_keystrokes("f3");
        cx.simulate_keystrokes("f3");
        let after_plain = "a = set()\nplain".len();
        window
            .update(cx, |e, w, cx| {
                assert_eq!(e.match_index, 2);
                assert_eq!(e.search_display.status(), ("3 of 3".into(), false, true));
                e.input
                    .update(cx, |i, cx| i.select_range(after_plain..after_plain, cx));
                w.focus(&e.input.focus_handle(cx), cx);
            })
            .unwrap();
        cx.update(|w, cx| {
            w.dispatch_keystroke(gpui::Keystroke::parse("enter").unwrap(), cx);
        });
        // Second edit arrives while the first search is still running.
        window
            .update(cx, |e, _, _| assert!(e.matches.is_empty()))
            .unwrap();
        cx.update(|w, cx| {
            w.dispatch_keystroke(
                gpui::Keystroke {
                    modifiers: gpui::Modifiers::default(),
                    key: "x".into(),
                    key_char: Some("x".into()),
                },
                cx,
            );
        });
        cx.run_until_parked();
        window
            .update(cx, |e, _, cx| {
                let input = e.input.read(cx);
                assert_eq!(
                    input.content.as_ref(),
                    "a = set()\nplain\nx\nb = set()\nother\nc = set()\n"
                );
                assert_eq!(
                    input.selection_range(),
                    (after_plain + 2)..(after_plain + 2)
                );
                assert_eq!(e.matches.len(), 3);
                assert_eq!(e.match_index, 2);
                assert_eq!(e.search_display.status(), ("3 of 3".into(), false, true));
            })
            .unwrap();
        // Deleting the second match when it is current advances to the next
        // match after its position; deleting the last wraps to the first.
        cx.simulate_keystrokes("shift-f3");
        window
            .update(cx, |e, _, cx| {
                assert_eq!(e.match_index, 1);
                let second = e.matches[1].from..e.matches[1].to;
                e.input.update(cx, |i, cx| i.select_range(second, cx));
            })
            .unwrap();
        cx.simulate_keystrokes("backspace");
        cx.run_until_parked();
        window
            .update(cx, |e, _, cx| {
                assert_eq!(e.matches.len(), 2);
                assert_eq!(e.match_index, 1);
                assert_eq!(e.search_display.status(), ("2 of 2".into(), false, true));
                let last = e.matches[1].from..e.matches[1].to;
                e.input.update(cx, |i, cx| i.select_range(last, cx));
            })
            .unwrap();
        cx.simulate_keystrokes("backspace");
        cx.run_until_parked();
        window
            .update(cx, |e, _, _| {
                assert_eq!(e.matches.len(), 1);
                assert_eq!(e.match_index, 0);
                assert_eq!(e.search_display.status(), ("1 of 1".into(), false, true));
            })
            .unwrap();
    }

    #[gpui::test]
    fn find_bar_keeps_last_result_and_ignores_step_or_replace_while_searching(
        cx: &mut TestAppContext,
    ) {
        let original = "a = set()\nplain\nb = set()\nother\nc = set()\n";
        let (_dir, window) = open_find_test_window(cx, original);
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let m = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        window
            .update(cx, |e, w, cx| w.focus(&e.input.focus_handle(cx), cx))
            .unwrap();
        cx.simulate_keystrokes(&format!("{m}-f"));
        cx.simulate_input("set");
        cx.run_until_parked();
        cx.simulate_keystrokes("f3");
        let replace = cx.debug_bounds("replace-with").unwrap();
        cx.simulate_click(
            replace.origin + point(px(3.), px(3.)),
            gpui::Modifiers::default(),
        );
        cx.simulate_input("get");
        cx.run_until_parked();
        let after_plain = "a = set()\nplain".len();
        window
            .update(cx, |e, w, cx| {
                assert_eq!(e.search_display.status(), ("2 of 3".into(), false, true));
                e.input
                    .update(cx, |i, cx| i.select_range(after_plain..after_plain, cx));
                w.focus(&e.input.focus_handle(cx), cx);
            })
            .unwrap();
        // Right after an edit, before the background search answers: the bar
        // keeps its settled status and is not marked bad, while step and
        // replace refuse to use old offsets.
        cx.update(|w, cx| {
            w.dispatch_keystroke(
                gpui::Keystroke {
                    modifiers: gpui::Modifiers::default(),
                    key: "x".into(),
                    key_char: Some("x".into()),
                },
                cx,
            );
        });
        let edited = "a = set()\nplainx\nb = set()\nother\nc = set()\n";
        cx.update(|w, cx| {
            w.dispatch_keystroke(gpui::Keystroke::parse("f3").unwrap(), cx);
        });
        window
            .update(cx, |e, _, cx| {
                assert!(e.matches.is_empty());
                assert_eq!(e.search_display.status(), ("2 of 3".into(), false, true));
                e.step_match(true, cx);
                e.replace_matches(false, cx);
                e.replace_matches(true, cx);
                let input = e.input.read(cx);
                assert_eq!(input.content.as_ref(), edited);
                assert_eq!(
                    input.selection_range(),
                    (after_plain + 1)..(after_plain + 1)
                );
                assert_eq!(e.search_display.status(), ("2 of 3".into(), false, true));
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |e, _, cx| {
                assert_eq!(e.matches.len(), 3);
                assert_eq!(e.match_index, 1);
                assert_eq!(e.search_display.status(), ("2 of 3".into(), false, true));
                assert_eq!(
                    e.input.read(cx).selection_range(),
                    (after_plain + 1)..(after_plain + 1)
                );
            })
            .unwrap();
        // A query with no match stays unbad while running, then turns bad once
        // the finished search finds nothing.
        let find = cx.debug_bounds("find-query").unwrap();
        cx.simulate_click(
            find.origin + point(px(3.), px(3.)),
            gpui::Modifiers::default(),
        );
        cx.simulate_keystrokes(&format!("{m}-a"));
        cx.update(|w, cx| {
            for ch in "missing".chars() {
                let key = ch.to_string();
                w.dispatch_keystroke(
                    gpui::Keystroke {
                        modifiers: gpui::Modifiers::default(),
                        key: key.clone(),
                        key_char: Some(key),
                    },
                    cx,
                );
            }
        });
        window
            .update(cx, |e, _, _| {
                assert!(e.matches.is_empty());
                assert_eq!(e.search_display.status(), ("2 of 3".into(), false, true));
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |e, _, _| {
                assert!(e.matches.is_empty());
                assert_eq!(
                    e.search_display.status(),
                    ("No results".into(), true, false)
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn edits_and_reloads_before_the_current_match_keep_it_current(cx: &mut TestAppContext) {
        let original = "a = set()\nplain\nb = set()\nother\nc = set()\n";
        let (dir, window) = open_find_test_window(cx, original);
        let path = dir.path().join("sample.py");
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let m = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        window
            .update(cx, |e, w, cx| w.focus(&e.input.focus_handle(cx), cx))
            .unwrap();
        cx.simulate_keystrokes(&format!("{m}-f"));
        cx.simulate_input("set");
        cx.run_until_parked();

        // Deleting before match 2 keeps match 2 current.
        cx.simulate_keystrokes("f3");
        let after_plain = "a = set()\nplain".len();
        window
            .update(cx, |e, w, cx| {
                assert_eq!(e.match_index, 1);
                e.input
                    .update(cx, |i, cx| i.select_range(after_plain..after_plain, cx));
                w.focus(&e.input.focus_handle(cx), cx);
            })
            .unwrap();
        cx.simulate_keystrokes("backspace");
        window
            .update(cx, |e, _, cx| {
                assert_eq!(e.matches.len(), 3);
                assert_eq!(e.match_index, 1);
                assert_eq!(e.search_display.status(), ("2 of 3".into(), false, true));
                assert_eq!(
                    e.input.read(cx).selection_range(),
                    (after_plain - 1)..(after_plain - 1)
                );
            })
            .unwrap();

        // Deleting before match 3 keeps match 3 current rather than wrapping.
        cx.simulate_keystrokes("f3");
        let after_plai = after_plain - 1;
        window
            .update(cx, |e, w, cx| {
                assert_eq!(e.match_index, 2);
                e.input
                    .update(cx, |i, cx| i.select_range(after_plai..after_plai, cx));
                w.focus(&e.input.focus_handle(cx), cx);
            })
            .unwrap();
        cx.simulate_keystrokes("backspace");
        window
            .update(cx, |e, _, cx| {
                assert_eq!(e.matches.len(), 3);
                assert_eq!(e.match_index, 2);
                assert_eq!(e.search_display.status(), ("3 of 3".into(), false, true));
                assert_eq!(
                    e.input.read(cx).selection_range(),
                    (after_plai - 1)..(after_plai - 1)
                );
            })
            .unwrap();

        // Pasting more bytes than the gap between matches 2 and 3 into line 2
        // keeps match 3 current instead of slipping back to match 2.
        let pasted = "012345678901234567890123456789";
        let before_paste = after_plai - 1;
        cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(pasted.into())));
        cx.simulate_keystrokes(&format!("{m}-v"));
        window
            .update(cx, |e, _, cx| {
                assert_eq!(e.matches.len(), 3);
                assert_eq!(e.match_index, 2);
                assert_eq!(e.search_display.status(), ("3 of 3".into(), false, true));
                let caret = before_paste + pasted.len();
                assert_eq!(e.input.read(cx).selection_range(), caret..caret);
            })
            .unwrap();

        // Two deletions in a row before the search answers both shift the
        // stored offset, keeping match 2 current.
        cx.simulate_keystrokes("shift-f3");
        let after_paste = before_paste + pasted.len();
        window
            .update(cx, |e, w, cx| {
                assert_eq!(e.match_index, 1);
                e.input
                    .update(cx, |i, cx| i.select_range(after_paste..after_paste, cx));
                w.focus(&e.input.focus_handle(cx), cx);
            })
            .unwrap();
        cx.update(|w, cx| {
            w.dispatch_keystroke(gpui::Keystroke::parse("backspace").unwrap(), cx);
        });
        window
            .update(cx, |e, _, _| assert!(e.matches.is_empty()))
            .unwrap();
        cx.update(|w, cx| {
            w.dispatch_keystroke(gpui::Keystroke::parse("backspace").unwrap(), cx);
        });
        cx.run_until_parked();
        window
            .update(cx, |e, _, cx| {
                assert_eq!(e.matches.len(), 3);
                assert_eq!(e.match_index, 1);
                assert_eq!(e.search_display.status(), ("2 of 3".into(), false, true));
                let caret = after_paste - 2;
                assert_eq!(e.input.read(cx).selection_range(), caret..caret);
            })
            .unwrap();

        // Reloading from disk when text before the current match shrinks or
        // grows keeps the current match and leaves the caret alone.
        window
            .update(cx, |e, _, cx| {
                e.dirty = false;
                e.load(true, cx);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |e, _, _| assert_eq!(e.match_index, 1))
            .unwrap();
        cx.simulate_keystrokes("f3");
        let on_line_two = "a = set()\np".len();
        window
            .update(cx, |e, w, cx| {
                assert!(!e.dirty);
                assert_eq!(e.match_index, 2);
                e.input
                    .update(cx, |i, cx| i.select_range(on_line_two..on_line_two, cx));
                w.focus(&e.input.focus_handle(cx), cx);
            })
            .unwrap();
        std::fs::write(&path, "a = set()\np\nb = set()\nother\nc = set()\n").unwrap();
        window.update(cx, |e, _, cx| e.load(false, cx)).unwrap();
        cx.run_until_parked();
        window
            .update(cx, |e, _, cx| {
                assert_eq!(e.matches.len(), 3);
                assert_eq!(e.match_index, 2);
                assert_eq!(e.search_display.status(), ("3 of 3".into(), false, true));
                assert_eq!(e.input.read(cx).selection_range(), on_line_two..on_line_two);
            })
            .unwrap();
        std::fs::write(
            &path,
            format!("a = set()\np{pasted}\nb = set()\nother\nc = set()\n"),
        )
        .unwrap();
        window.update(cx, |e, _, cx| e.load(false, cx)).unwrap();
        cx.run_until_parked();
        window
            .update(cx, |e, _, cx| {
                assert_eq!(e.matches.len(), 3);
                assert_eq!(e.match_index, 2);
                assert_eq!(e.search_display.status(), ("3 of 3".into(), false, true));
                assert_eq!(e.input.read(cx).selection_range(), on_line_two..on_line_two);
            })
            .unwrap();
    }

    #[gpui::test]
    fn editor_load_find_save_and_external_edits_preserve_the_draft(cx: &mut TestAppContext) {
        let path = std::env::temp_dir().join(format!("monocode-editor-{}.rs", std::process::id()));
        std::fs::write(&path, "fn hello() {}\r\n// hello 🙂\r\n").unwrap();
        let file = path.to_string_lossy().into_owned();
        let window = cx.update(|cx| {
            input::bind(cx);
            bind(cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(600.), px(400.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| {
                    let git = cx.new(|cx| {
                        ProjectGit::new(std::env::temp_dir().to_string_lossy().into_owned(), cx)
                    });
                    cx.new(|cx| FileEditor::new(file, git, cx))
                },
            )
            .unwrap()
        });
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        window
            .update(cx, |e, w, cx| {
                assert!(e.document.is_some());
                assert!(!e.dirty);
                assert_eq!(
                    e.input.read(cx).content.as_ref(),
                    "fn hello() {}\n// hello 🙂\n"
                );
                // Go to Line starts from the caret's place and jumps on Enter.
                let before = e.input.read(cx).caret();
                e.open_go_to_line(w, cx);
                assert_eq!(e.goto.read(cx).content.as_ref(), "1:1");
                e.goto.update(cx, |i, cx| i.set_text("2:4".into(), cx));
                e.go_to_line(cx);
                assert!(!e.goto_open);
                assert_eq!(e.input.read(cx).caret(), 17);
                e.open_go_to_line(w, cx);
                assert_eq!(e.goto.read(cx).content.as_ref(), "2:4");
                e.goto.update(cx, |i, cx| i.set_text("two".into(), cx));
                e.go_to_line(cx);
                assert!(e.goto_open, "stays open on what names no line");
                e.dismiss_search(w, cx);
                assert!(!e.goto_open);
                e.input
                    .update(cx, |i, cx| i.select_range(before..before, cx));
                e.open_search(w, cx);
                e.search.update(cx, |i, cx| i.set_text("hello".into(), cx));
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |e, w, cx| {
                assert_eq!(e.matches.len(), 2);
                e.step_match(false, cx);
                assert_eq!(e.match_index, 1);
                e.dismiss_search(w, cx);
                e.input
                    .update(cx, |i, cx| i.replace_text_in_range(None, "world", w, cx));
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |e, _, cx| {
                assert!(e.dirty);
                e.save(cx);
            })
            .unwrap();
        cx.run_until_parked();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "fn hello() {}\r\n// world 🙂\r\n"
        );
        window
            .update(cx, |e, w, cx| {
                assert!(!e.dirty);
                e.input
                    .update(cx, |i, cx| i.replace_text_in_range(None, " draft", w, cx));
            })
            .unwrap();
        cx.run_until_parked();
        let replacement = path.with_extension("swap");
        std::fs::write(&replacement, "external\n").unwrap();
        std::fs::rename(&replacement, &path).unwrap();
        window
            .update(cx, |e, _, cx| e.set_visible(true, cx))
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |e, _, cx| {
                assert!(e.disk_changed);
                assert!(e.dirty);
                assert!(e.input.read(cx).content.contains("draft"));
                e.save(cx);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |e, _, _| {
                assert!(e.dirty);
                assert!(e.error.as_ref().unwrap().contains("changed on disk"));
            })
            .unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "external\n");
        // With the draft undone, the next check shows what is on disk, though
        // the file has not changed since the check that reported it.
        window
            .update(cx, |e, w, cx| {
                let saved = e.document.as_ref().unwrap().text.clone();
                e.input.update(cx, |i, cx| {
                    i.select_range(0..i.content.len(), cx);
                    i.replace_text_in_range(None, &saved, w, cx);
                });
            })
            .unwrap();
        cx.run_until_parked();
        cx.executor().advance_clock(FILE_POLL);
        cx.run_until_parked();
        window
            .update(cx, |e, _, cx| {
                assert!(!e.dirty && !e.disk_changed);
                assert_eq!(e.input.read(cx).content.as_ref(), "external\n");
            })
            .unwrap();
        std::fs::write(&path, include_bytes!("../assets/socode.png")).unwrap();
        window.update(cx, |e, _, cx| e.load(true, cx)).unwrap();
        cx.run_until_parked();
        window
            .update(cx, |e, _, _| {
                assert!(e.image.is_some());
                assert!(!e.dirty);
                assert!(e.document.is_none());
            })
            .unwrap();
        std::fs::remove_file(path).unwrap();
    }
}
