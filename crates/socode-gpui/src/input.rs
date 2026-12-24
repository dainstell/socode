// Native text-input plumbing adapted from GPUI's Apache-2.0 examples/input.rs.
// Copyright Zed Industries. See NOTICE for source and license.
use gpui::{
    App, AvailableSpace, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Element,
    ElementId, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, GlobalElementId, Hsla, ImgResourceLoader, InspectorElementId, KeyBinding, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Resource, Role,
    SharedString, Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine,
    actions, div, fill, point, prelude::*, px, relative, rgb, size,
};
use std::{borrow::Cow, ops::Range};
use unicode_segmentation::UnicodeSegmentation;

mod code;
pub(crate) use code::EditorNotice;
mod command;
mod comment;
mod context_menu;
pub(crate) use context_menu::MenuDelegate;
mod history;
mod image_pills;
mod mention;
mod spelling;
pub(crate) use command::{Command, CommandRemoved};
use history::EditKind;
use mention::{DisplayLayout, MentionIcon};

const MAX_BYTES: usize = 64 * 1024;
const LINE_HEIGHT: f32 = 22.;
// The composer field starts two lines tall and grows to 140px before
// scrolling. The enclosing composer supplies its own vertical padding.
const MIN_HEIGHT: f32 = LINE_HEIGHT * 2.;
const MAX_HEIGHT: f32 = 140.;
const FONT_SIZE: f32 = 14.;
const CARET_WIDTH: Pixels = px(1.5);
// A row that fills the field still leaves room for the caret after its last character, as
// NSTextView's line fragment padding does.
fn wrap_width(field_width: Pixels) -> Pixels {
    (field_width - CARET_WIDTH).max(px(0.))
}
actions!(
    composer,
    [
        FoldCode,
        UnfoldCode,
        FoldAll,
        UnfoldAll,
        Complete,
        DismissCompletion,
        Undo,
        Redo,
        Indent,
        Outdent,
        ToggleComment,
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectAll,
        Home,
        End,
        SelectHome,
        SelectEnd,
        DocumentStart,
        DocumentEnd,
        SelectDocumentStart,
        SelectDocumentEnd,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        DeleteWordLeft,
        DeleteWordRight,
        DeleteToHome,
        DeleteToEnd,
        Paste,
        Cut,
        Copy,
        Newline,
        Submit,
        SubmitSecondary,
        Up,
        Down,
        GoToDefinition,
        FindUsages,
        ShowHover,
        ShowSignature,
        ShowContextActions,
        RenameSymbol,
        GoToDeclaration,
        GoToTypeDefinition,
        GoToImplementation,
        ExpandSelection,
        ShrinkSelection,
        DuplicateLine,
        MoveLineUp,
        MoveLineDown,
        ToggleColumnSelection,
        AddCaretAbove,
        AddCaretBelow,
        SelectNextOccurrence,
        SelectAllOccurrences,
        JoinLines,
        DeleteLine,
        NewLineAbove,
        ReindentLines,
        PageUp,
        PageDown,
        SelectPageUp,
        SelectPageDown,
        MatchBracket
    ]
);
/// The code actions of one kind at the caret, such as `refactor.extract`
/// or `source.organizeImports`: the code menu's Refactor rows.
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = composer, no_json)]
pub(crate) struct CodeActionsOfKind(pub SharedString);
pub struct Submitted;
/// Cmd/Ctrl+Enter in a composer that sends either way, asking for the
/// opposite of its usual follow-up behavior.
pub struct AlternateSubmitted;
pub struct Changed;
pub(crate) enum CodeAction {
    Stage(usize),
    Revert(usize),
}
pub struct Rejected(pub &'static str);

pub fn bind(cx: &mut App) {
    let selection_modifier = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    cx.bind_keys([KeyBinding::new(
        &format!("{selection_modifier}-c"),
        Copy,
        Some("TranscriptSelection"),
    )]);
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some("Composer")),
        KeyBinding::new("shift-backspace", Backspace, Some("Composer")),
        KeyBinding::new("delete", Delete, Some("Composer")),
        KeyBinding::new("left", Left, Some("Composer")),
        KeyBinding::new("right", Right, Some("Composer")),
        KeyBinding::new("shift-left", SelectLeft, Some("Composer")),
        KeyBinding::new("shift-right", SelectRight, Some("Composer")),
        KeyBinding::new("up", Up, Some("Composer")),
        KeyBinding::new("down", Down, Some("Composer")),
        KeyBinding::new("shift-up", SelectUp, Some("Composer")),
        KeyBinding::new("shift-down", SelectDown, Some("Composer")),
        KeyBinding::new("home", Home, Some("Composer")),
        KeyBinding::new("end", End, Some("Composer")),
        KeyBinding::new("shift-home", SelectHome, Some("Composer")),
        KeyBinding::new("shift-end", SelectEnd, Some("Composer")),
        KeyBinding::new("shift-enter", Newline, Some("Composer")),
        // Option+Enter adds a line too; a code editor keeps it for its actions.
        KeyBinding::new("alt-enter", Newline, Some("Composer && !CodeEditor")),
        KeyBinding::new("enter", Submit, Some("Composer")),
    ]);
    let modifier = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    cx.bind_keys([
        KeyBinding::new("ctrl-space", Complete, Some("CodeEditor")),
        KeyBinding::new("cmd-alt-[", FoldCode, Some("CodeEditor")),
        KeyBinding::new("cmd-alt-]", UnfoldCode, Some("CodeEditor")),
        KeyBinding::new("ctrl-shift-[", FoldCode, Some("CodeEditor")),
        KeyBinding::new("ctrl-shift-]", UnfoldCode, Some("CodeEditor")),
        KeyBinding::new("cmd-alt-shift-[", FoldAll, Some("CodeEditor")),
        KeyBinding::new("cmd-alt-shift-]", UnfoldAll, Some("CodeEditor")),
        KeyBinding::new("escape", DismissCompletion, Some("CodeEditor")),
        KeyBinding::new("tab", Indent, Some("CodeEditor")),
        KeyBinding::new("shift-tab", Outdent, Some("CodeEditor")),
        KeyBinding::new("cmd-/", ToggleComment, Some("CodeEditor")),
        KeyBinding::new("ctrl-/", ToggleComment, Some("CodeEditor")),
        KeyBinding::new("f12", GoToDefinition, Some("CodeEditor")),
        KeyBinding::new(&format!("{modifier}-b"), GoToDefinition, Some("CodeEditor")),
        KeyBinding::new("shift-f12", FindUsages, Some("CodeEditor")),
        KeyBinding::new("alt-enter", ShowContextActions, Some("CodeEditor")),
        KeyBinding::new("shift-f6", RenameSymbol, Some("CodeEditor")),
        KeyBinding::new("cmd-f12", GoToImplementation, Some("CodeEditor")),
        KeyBinding::new("ctrl-f12", GoToImplementation, Some("CodeEditor")),
        KeyBinding::new("alt-up", ExpandSelection, Some("CodeEditor")),
        KeyBinding::new("alt-down", ShrinkSelection, Some("CodeEditor")),
        KeyBinding::new("alt-shift-up", MoveLineUp, Some("CodeEditor")),
        KeyBinding::new("alt-shift-down", MoveLineDown, Some("CodeEditor")),
        KeyBinding::new("cmd-shift-8", ToggleColumnSelection, Some("CodeEditor")),
        KeyBinding::new("ctrl-shift-8", ToggleColumnSelection, Some("CodeEditor")),
        KeyBinding::new("f1", ShowHover, Some("CodeEditor")),
        // Not Cmd+Shift+Space: the quick composer takes that system-wide.
        KeyBinding::new("ctrl-shift-space", ShowSignature, Some("CodeEditor")),
    ]);
    let [duplicate, above, below, next, all] = caret_keys();
    cx.bind_keys([
        KeyBinding::new(duplicate, DuplicateLine, Some("CodeEditor")),
        KeyBinding::new(above, AddCaretAbove, Some("CodeEditor")),
        KeyBinding::new(below, AddCaretBelow, Some("CodeEditor")),
        KeyBinding::new(next, SelectNextOccurrence, Some("CodeEditor")),
        KeyBinding::new(all, SelectAllOccurrences, Some("CodeEditor")),
    ]);
    cx.bind_keys([
        KeyBinding::new(&format!("{modifier}-z"), Undo, Some("Composer")),
        KeyBinding::new(&format!("{modifier}-shift-z"), Redo, Some("Composer")),
        KeyBinding::new(&format!("{modifier}-a"), SelectAll, Some("Composer")),
        KeyBinding::new(&format!("{modifier}-c"), Copy, Some("Composer")),
        KeyBinding::new(&format!("{modifier}-v"), Paste, Some("Composer")),
        KeyBinding::new(&format!("{modifier}-x"), Cut, Some("Composer")),
        KeyBinding::new(
            &format!("{modifier}-enter"),
            SubmitSecondary,
            Some("Composer"),
        ),
    ]);
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            KeyBinding::new("cmd-left", Home, Some("Composer")),
            KeyBinding::new("cmd-right", End, Some("Composer")),
            KeyBinding::new("cmd-shift-left", SelectHome, Some("Composer")),
            KeyBinding::new("cmd-shift-right", SelectEnd, Some("Composer")),
            KeyBinding::new("cmd-up", DocumentStart, Some("Composer")),
            KeyBinding::new("cmd-down", DocumentEnd, Some("Composer")),
            KeyBinding::new("cmd-shift-up", SelectDocumentStart, Some("Composer")),
            KeyBinding::new("cmd-shift-down", SelectDocumentEnd, Some("Composer")),
            KeyBinding::new("ctrl-backspace", Backspace, Some("Composer")),
            KeyBinding::new("ctrl-shift-backspace", Backspace, Some("Composer")),
            KeyBinding::new("alt-shift-backspace", DeleteWordLeft, Some("Composer")),
            KeyBinding::new("ctrl-alt-shift-backspace", DeleteWordLeft, Some("Composer")),
            KeyBinding::new("cmd-shift-backspace", DeleteToHome, Some("Composer")),
            KeyBinding::new("cmd-backspace", DeleteToHome, Some("Composer")),
            KeyBinding::new("cmd-delete", DeleteToEnd, Some("Composer")),
            // Cocoa's control keys, in every field and the code editor.
            KeyBinding::new("ctrl-a", Home, Some("Composer")),
            KeyBinding::new("ctrl-e", End, Some("Composer")),
            KeyBinding::new("ctrl-b", Left, Some("Composer")),
            KeyBinding::new("ctrl-f", Right, Some("Composer")),
            KeyBinding::new("ctrl-p", Up, Some("Composer")),
            KeyBinding::new("ctrl-n", Down, Some("Composer")),
            KeyBinding::new("ctrl-left", Home, Some("Composer")),
            KeyBinding::new("ctrl-right", End, Some("Composer")),
            KeyBinding::new("ctrl-shift-a", SelectHome, Some("Composer")),
            KeyBinding::new("ctrl-shift-e", SelectEnd, Some("Composer")),
            KeyBinding::new("ctrl-shift-b", SelectLeft, Some("Composer")),
            KeyBinding::new("ctrl-shift-f", SelectRight, Some("Composer")),
            KeyBinding::new("ctrl-shift-p", SelectUp, Some("Composer")),
            KeyBinding::new("ctrl-shift-n", SelectDown, Some("Composer")),
            KeyBinding::new("ctrl-shift-left", SelectHome, Some("Composer")),
            KeyBinding::new("ctrl-shift-right", SelectEnd, Some("Composer")),
            KeyBinding::new("ctrl-alt-b", WordLeft, Some("Composer")),
            KeyBinding::new("ctrl-alt-f", WordRight, Some("Composer")),
            KeyBinding::new("ctrl-alt-shift-b", SelectWordLeft, Some("Composer")),
            KeyBinding::new("ctrl-alt-shift-f", SelectWordRight, Some("Composer")),
            KeyBinding::new("ctrl-d", Delete, Some("Composer")),
            KeyBinding::new("ctrl-h", Backspace, Some("Composer")),
            KeyBinding::new("ctrl-k", DeleteToEnd, Some("Composer")),
            KeyBinding::new("ctrl-alt-backspace", DeleteWordLeft, Some("Composer")),
        ]);
    } else {
        cx.bind_keys([
            KeyBinding::new("ctrl-y", Redo, Some("Composer")),
            KeyBinding::new("ctrl-home", DocumentStart, Some("Composer")),
            KeyBinding::new("ctrl-end", DocumentEnd, Some("Composer")),
            KeyBinding::new("ctrl-shift-home", SelectDocumentStart, Some("Composer")),
            KeyBinding::new("ctrl-shift-end", SelectDocumentEnd, Some("Composer")),
        ]);
    }
    let word_modifier = if cfg!(target_os = "macos") {
        "alt"
    } else {
        "ctrl"
    };
    // After the keys above: ⌘⌫ deletes the line in the editor, to the start
    // of the line in other fields.
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-j", JoinLines, Some("CodeEditor")),
        KeyBinding::new("pageup", PageUp, Some("CodeEditor")),
        KeyBinding::new("pagedown", PageDown, Some("CodeEditor")),
        KeyBinding::new("shift-pageup", SelectPageUp, Some("CodeEditor")),
        KeyBinding::new("shift-pagedown", SelectPageDown, Some("CodeEditor")),
        KeyBinding::new("ctrl-m", MatchBracket, Some("CodeEditor")),
        KeyBinding::new("ctrl-alt-i", ReindentLines, Some("CodeEditor")),
    ]);
    cx.bind_keys([
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-backspace"
            } else {
                "ctrl-shift-k"
            },
            DeleteLine,
            Some("CodeEditor"),
        ),
        KeyBinding::new(
            &format!("{modifier}-alt-enter"),
            NewLineAbove,
            Some("CodeEditor"),
        ),
    ]);
    cx.bind_keys([
        KeyBinding::new(&format!("{word_modifier}-left"), WordLeft, Some("Composer")),
        KeyBinding::new(
            &format!("{word_modifier}-right"),
            WordRight,
            Some("Composer"),
        ),
        KeyBinding::new(
            &format!("{word_modifier}-shift-left"),
            SelectWordLeft,
            Some("Composer"),
        ),
        KeyBinding::new(
            &format!("{word_modifier}-shift-right"),
            SelectWordRight,
            Some("Composer"),
        ),
        KeyBinding::new(
            &format!("{word_modifier}-backspace"),
            DeleteWordLeft,
            Some("Composer"),
        ),
        KeyBinding::new(
            &format!("{word_modifier}-delete"),
            DeleteWordRight,
            Some("Composer"),
        ),
    ]);
}

/// The code editor's keys for duplicating lines, adding carets and adding
/// occurrences: IntelliJ's where the app leaves them free. Its ⌘D (and
/// Windows' Ctrl+D) split a pane here, ⌥⌥↑ is a double tap no binding can
/// hold, and the arrow chords are taken on Windows and Linux by sessions,
/// panes, line moves and changes.
/// In order: Duplicate Line, Add Caret Above and Below, Select Next and
/// All Occurrences.
pub(crate) fn caret_keys() -> [&'static str; 5] {
    if cfg!(target_os = "macos") {
        [
            "alt-shift-d",
            "ctrl-shift-up",
            "ctrl-shift-down",
            "ctrl-g",
            "ctrl-cmd-g",
        ]
    } else {
        [
            "alt-shift-d",
            "alt-pageup",
            "alt-pagedown",
            "alt-j",
            "ctrl-alt-shift-j",
        ]
    }
}

pub struct Input {
    context_menu: Option<context_menu::EditingMenu>,
    /// Right-clicks open the owner's menu instead of the shared one.
    delegate_menu: Option<MenuDelegate>,
    code: Option<code::Code>,
    history: history::History,
    /// Set by Backspace/Delete so the edit they make joins a deleting run,
    /// with the caret undo puts back.
    edit_kind: Option<(EditKind, Option<usize>)>,
    focus: FocusHandle,
    height: f32,
    single_line: bool,
    /// Wraps at the field width like a textarea, but never accepts line breaks.
    one_paragraph: bool,
    read_only: bool,
    secret: bool,
    max_chars: Option<usize>,
    centered: bool,
    placeholder: SharedString,
    placeholder_alpha: Option<f32>,
    label: SharedString,
    font_size: f32,
    line_height: f32,
    min_height: f32,
    max_height: f32,
    /// A textarea that takes Enter as a newline and submits on Cmd/Ctrl+Enter.
    secondary_submit: bool,
    /// Emit [`AlternateSubmitted`] on Cmd/Ctrl+Enter instead of ignoring it.
    alternate_submit: bool,
    pub content: SharedString,
    selection: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    composer_tokens: Vec<Range<usize>>,
    /// Attached images; their `[Image #N]` markers draw as pills.
    image_count: usize,
    inline_commands: bool,
    selected_command: Option<Command>,
    lines: Vec<WrappedLine>,
    bounds: Option<Bounds<Pixels>>,
    scroll_x: Pixels,
    scroll_y: Pixels,
    /// Incremented on explicit scrolling (not layout clamping or paint reveals).
    user_scroll: u64,
    manual_scroll: bool,
    reveal_in_parent: bool,
    reveal_pending: bool,
    selecting: bool,
    drag_position: Option<Point<Pixels>>,
    autoscroll: Option<gpui::Task<()>>,
}
impl EventEmitter<Submitted> for Input {}
impl EventEmitter<AlternateSubmitted> for Input {}
impl EventEmitter<Changed> for Input {}
impl EventEmitter<Rejected> for Input {}
impl EventEmitter<CodeAction> for Input {}
impl Focusable for Input {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Input {
    /// Keep authentication text out of drawing, accessibility and clipboard.
    pub(crate) fn set_secret(&mut self, secret: bool) {
        self.secret = secret;
        if secret {
            self.history.clear();
        }
    }
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            context_menu: None,
            delegate_menu: None,
            code: None,
            history: Default::default(),
            edit_kind: None,
            focus: cx.focus_handle(),
            height: MIN_HEIGHT,
            single_line: false,
            one_paragraph: false,
            read_only: false,
            secret: false,
            max_chars: None,
            centered: false,
            placeholder: "Ask, build, or describe a change…".into(),
            placeholder_alpha: None,
            label: "Message composer".into(),
            font_size: FONT_SIZE,
            line_height: LINE_HEIGHT,
            min_height: MIN_HEIGHT,
            max_height: MAX_HEIGHT,
            secondary_submit: false,
            alternate_submit: false,
            content: "".into(),
            selection: 0..0,
            reversed: false,
            marked: None,
            composer_tokens: Vec::new(),
            image_count: 0,
            inline_commands: false,
            selected_command: None,
            lines: Vec::new(),
            bounds: None,
            scroll_x: px(0.),
            scroll_y: px(0.),
            user_scroll: 0,
            manual_scroll: false,
            reveal_in_parent: false,
            reveal_pending: false,
            selecting: false,
            drag_position: None,
            autoscroll: None,
        }
    }
    pub fn search(cx: &mut Context<Self>) -> Self {
        let mut input = Self::new(cx);
        input.height = 20.;
        input.single_line = true;
        input.placeholder = "Search".into();
        input.label = "Search sessions".into();
        input
    }
    /// A one-line field inside a popover, such as a picker's search box.
    /// Only `placeholder_color`'s alpha is kept; its ink follows the theme.
    pub fn field(
        label: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        placeholder_color: Hsla,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = Self::search(cx);
        input.label = label.into();
        input.placeholder = placeholder.into();
        input.placeholder_alpha = Some(placeholder_color.a);
        // Picker search fields are `text-[13px]`.
        input.font_size = 13.;
        input
    }
    /// A wrapping, one-paragraph field that submits on Enter and never takes
    /// line breaks, such as a dialog's title. Only `placeholder_color`'s alpha
    /// is kept; its ink follows the theme.
    pub(crate) fn title_field(
        label: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        placeholder_color: Hsla,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = Self::new(cx);
        input.label = label.into();
        input.placeholder = placeholder.into();
        input.placeholder_alpha = Some(placeholder_color.a);
        input.one_paragraph = true;
        input.font_size = 18.;
        input.line_height = 24.;
        input.height = 24.;
        input.min_height = 24.;
        input.max_height = 24. * 6.;
        input
    }
    /// The large single-line field heading a command panel.
    pub fn command_field(
        label: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = Self::search(cx);
        input.label = label.into();
        input.placeholder = placeholder.into();
        input.placeholder_alpha = Some(0.38);
        input.font_size = 17.;
        input.line_height = 24.;
        input.height = 24.;
        input
    }
    /// GitChangesPanel's commit message: a one-row `text-[13px] leading-5`
    /// textarea growing to `max-h-40` less its `py-1`.
    pub fn commit_message(cx: &mut Context<Self>) -> Self {
        let mut input = Self::new(cx);
        input.label = "Commit message".into();
        input.font_size = 13.;
        input.line_height = 20.;
        input.height = 20.;
        input.min_height = 20.;
        input.max_height = 152.;
        input.placeholder_alpha = Some(0.35);
        input.secondary_submit = true;
        input
    }
    pub(crate) fn multiline_field(label: &str, placeholder: &str, cx: &mut Context<Self>) -> Self {
        let mut input = Self::commit_message(cx);
        input.label = label.to_owned().into();
        input.font_size = 12.;
        input.placeholder = placeholder.to_owned().into();
        input.height = 124.;
        input.min_height = 124.;
        input.max_height = 124.;
        input
    }
    /// A grid cell's value in its popover: Enter is a newline, Cmd/Ctrl+Enter
    /// submits, and the field grows to the popover's height.
    pub(crate) fn cell_value(cx: &mut Context<Self>) -> Self {
        let mut input = Self::memory_fact("Cell value", cx);
        input.secondary_submit = true;
        input.min_height = 36.;
        input.height = 36.;
        input.max_height = 264.;
        input
    }
    /// Lines of an action's dialog, such as its environment: two rows
    /// growing to five.
    pub(crate) fn action_lines(label: &str, placeholder: &str, cx: &mut Context<Self>) -> Self {
        let mut input = Self::commit_message(cx);
        input.label = label.to_owned().into();
        input.placeholder = placeholder.to_owned().into();
        input.font_size = 12.5;
        input.height = 40.;
        input.min_height = 40.;
        input.max_height = 100.;
        input
    }
    /// InboxComments' two-row textarea grows within the discussion page.
    pub(crate) fn inbox_comment(cx: &mut Context<Self>) -> Self {
        let mut input = Self::commit_message(cx);
        input.label = "Comment".into();
        input.placeholder = if cfg!(target_os = "macos") {
            "Leave a comment (⌘↩)"
        } else {
            "Leave a comment (Ctrl+Enter)"
        }
        .into();
        input.height = 40.;
        input.min_height = 40.;
        input.max_height = 144.;
        input
    }
    /// AutomationEditor uses a proportional, naturally growing prompt field.
    pub(crate) fn automation_instructions(cx: &mut Context<Self>) -> Self {
        let mut input = Self::commit_message(cx);
        input.label = "Instructions".into();
        input.placeholder = "Tell the agent what to do when this automation runs…".into();
        input.font_size = 14.;
        input.line_height = 22.;
        input.height = 88.;
        input.min_height = 88.;
        input.max_height = f32::MAX;
        input.reveal_in_parent = true;
        input
    }
    pub(crate) fn automation_name(cx: &mut Context<Self>) -> Self {
        let mut input = Self::search(cx);
        input.label = "Automation name".into();
        input.placeholder = "Untitled".into();
        input.font_size = 20.;
        input.line_height = 25.;
        input.height = 25.;
        input
    }
    /// The session composer: one line tall until the text grows.
    pub fn session_composer(cx: &mut Context<Self>) -> Self {
        let mut input = Self::new(cx);
        input.min_height = LINE_HEIGHT;
        input.height = LINE_HEIGHT;
        input
    }
    /// The Mono chat's composer, as tall as the session composer.
    pub(crate) fn mono_composer(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.min_height != LINE_HEIGHT {
            self.height = LINE_HEIGHT;
        }
        self.label = format!("Message {name}").into();
        self.placeholder = self.label.clone();
        self.font_size = 13.;
        self.line_height = LINE_HEIGHT;
        self.min_height = LINE_HEIGHT;
        self.max_height = 144.;
        self.height = self.height.clamp(self.min_height, self.max_height);
        cx.notify();
    }
    /// NewHabitPage's three-row AutoTextarea, capped like React's AutoTextarea.
    pub(crate) fn habit_instructions(cx: &mut Context<Self>) -> Self {
        let mut input = Self::commit_message(cx);
        input.label = "What it does".into();
        input.placeholder =
            "What it should do on each run, and when it's worth telling you about.".into();
        input.font_size = 12.;
        input.line_height = 20.;
        input.height = 60.;
        input.min_height = 60.;
        input.max_height = 320.;
        input.max_chars = Some(4000);
        input
    }
    pub(crate) fn markdown_editor(label: &str, cx: &mut Context<Self>) -> Self {
        let mut input = Self::commit_message(cx);
        input.label = label.to_string().into();
        input.min_height = 120.;
        input.max_height = 2000.;
        input.height = 120.;
        input
    }
    pub(crate) fn set_placeholder(
        &mut self,
        text: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let text = text.into();
        if self.placeholder != text {
            self.placeholder = text;
            cx.notify();
        }
    }
    pub(crate) fn set_alternate_submit(&mut self, value: bool) {
        self.alternate_submit = value;
    }
    pub(crate) fn set_read_only(&mut self, value: bool) {
        self.read_only = value;
    }
    pub(crate) fn set_max_chars(&mut self, value: usize) {
        self.max_chars = Some(value);
    }
    pub(crate) fn set_font_size(&mut self, size: f32) {
        self.font_size = size;
    }
    pub(crate) fn set_centered(&mut self, centered: bool) {
        self.centered = centered;
    }
    pub(crate) fn set_min_height(&mut self, height: f32) {
        self.min_height = height;
        self.height = self.height.max(height);
    }
    pub(crate) fn set_max_height(&mut self, height: f32) {
        self.max_height = height;
    }
    pub(crate) fn set_line_height(&mut self, height: f32) {
        self.line_height = height;
    }
    pub(crate) fn memory_fact(label: &str, cx: &mut Context<Self>) -> Self {
        let mut input = Self::commit_message(cx);
        input.label = label.to_string().into();
        input.font_size = 12.;
        input.line_height = 18.;
        input.min_height = 18.;
        input.max_height = 320.;
        input.height = 18.;
        input.secondary_submit = false;
        input
    }
    /// MessageQueue.tsx keeps its one-row textarea height while Shift+Enter
    /// inserts newlines; the field scrolls to the caret within that row.
    pub(crate) fn queued_message(cx: &mut Context<Self>) -> Self {
        let mut input = Self::memory_fact("Edit queued message", cx);
        input.max_height = input.min_height;
        input
    }
    pub(crate) fn select_range(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.manual_scroll = false;
        self.reveal_pending = self.reveal_in_parent;
        let range = self.clip_range(range);
        self.collapse_carets();
        self.unfold_range(&range);
        self.reveal_code();
        self.selection = range;
        self.reversed = false;
        cx.notify();
    }
    pub fn take(&mut self, cx: &mut Context<Self>) -> Option<String> {
        if self.is_composing() || self.content.trim().is_empty() {
            return None;
        }
        let text = self.content.to_string();
        self.content = "".into();
        self.history.clear();
        self.lines.clear();
        self.selection = 0..0;
        self.reversed = false;
        self.scroll_x = px(0.);
        self.scroll_y = px(0.);
        cx.notify();
        Some(text)
    }
    /// An empty composer hands its document and line keys (Cmd+arrows) on to
    /// the workspace's session and project navigation, as React's
    /// `emptyComposer` condition does. Returns whether it did.
    fn yields_navigation(&self, cx: &mut Context<Self>) -> bool {
        let yields = self.code.is_none()
            && !self.single_line
            && !self.one_paragraph
            && self.content.is_empty()
            && !self.is_composing();
        if yields {
            cx.propagate();
        }
        yields
    }
    /// Load text the person did not type, such as another item's value.
    /// Undo starts over; use [`Self::replace_all`] to keep it.
    pub(crate) fn set_text(&mut self, text: String, cx: &mut Context<Self>) {
        self.history.clear();
        self.load_text(text, cx);
    }
    fn load_text(&mut self, text: String, cx: &mut Context<Self>) {
        self.manual_scroll = false;
        self.reveal_pending = self.reveal_in_parent;
        self.clear_folds();
        self.content = text.into();
        self.lines.clear();
        self.code_changed();
        self.selection = self.content.len()..self.content.len();
        self.reversed = false;
        self.marked = None;
        self.scroll_x = px(0.);
        self.scroll_y = px(0.);
        cx.emit(Changed);
        cx.notify();
    }
    pub fn is_composing(&self) -> bool {
        self.marked.is_some()
    }
    /// Nothing is selected or being composed, and the caret is after the
    /// last character.
    pub(crate) fn caret_at_end(&self) -> bool {
        self.marked.is_none()
            && self.selection.is_empty()
            && self.selection.end == self.content.len()
    }
    pub(crate) fn selection_dragging(&self) -> bool {
        self.selecting
    }
    /// Takes the focus with the caret at the end, unless `position` is on the
    /// text: a click there is the input's own to place.
    pub(crate) fn focus_end_outside(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.bounds.is_some_and(|b| b.contains(&position)) {
            return;
        }
        window.focus(&self.focus, cx);
        let end = self.content.len();
        self.select_range(end..end, cx);
    }
    pub(crate) fn cursor_anchor(&self) -> Option<Bounds<Pixels>> {
        let bounds = self.bounds?;
        let origin =
            bounds.origin + self.position(self.cursor()) - point(self.scroll_x, self.scroll_y);
        Some(Bounds::new(origin, size(px(1.), self.line_height())))
    }
    #[cfg(test)]
    pub(crate) fn bounds(&self) -> Option<Bounds<Pixels>> {
        self.bounds
    }
    pub(crate) fn completion_token(&self) -> Option<socode_core::composer::Token> {
        if self.is_composing() || !self.selection.is_empty() {
            return None;
        }
        socode_core::composer::token_at(&self.content, self.cursor())
    }
    pub(crate) fn highlight_composer_tokens(
        &mut self,
        ranges: Vec<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        if self.composer_tokens != ranges {
            self.composer_tokens = ranges;
            cx.notify();
        }
    }
    pub(crate) fn replace_completion(
        &mut self,
        range: Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selection = self.clip_range(range);
        self.replace_text_in_range(None, text, window, cx);
    }
    /// Layouts and native text callbacks can still refer to the previous value.
    /// Every cursor and edit range must index the current UTF-8 buffer.
    fn clip_offset(&self, offset: usize) -> usize {
        let mut offset = offset.min(self.content.len());
        while !self.content.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    }
    fn clip_range(&self, range: Range<usize>) -> Range<usize> {
        let start = self.clip_offset(range.start);
        let end = self.clip_offset(range.end);
        start.min(end)..start.max(end)
    }
    fn replacement_range(&self, range: Option<Range<usize>>) -> Range<usize> {
        self.clip_range(
            range
                .map(|range| self.range8(range))
                .or_else(|| self.marked.clone())
                .unwrap_or_else(|| self.selection.clone()),
        )
    }
    fn cursor(&self) -> usize {
        self.clip_offset(if self.reversed {
            self.selection.start
        } else {
            self.selection.end
        })
    }
    fn scroll(
        &mut self,
        event: &gpui::ScrollWheelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.code.is_some() {
            self.code_scroll(event, window, cx);
            return;
        }
        if self.single_line {
            return;
        }
        let line_height = px(self.line_height);
        let total = self
            .lines
            .iter()
            .map(|line| line.size(line_height).height)
            .fold(px(0.), |a, b| a + b);
        let viewport = self.bounds.map_or(px(0.), |b| b.size.height);
        let max_scroll = (total - viewport).max(px(0.));
        if max_scroll <= px(0.) {
            return;
        }
        let next =
            (self.scroll_y - event.delta.pixel_delta(line_height).y).clamp(px(0.), max_scroll);
        if next == self.scroll_y {
            // Let the surrounding page scroll once the textarea reaches an edge.
            return;
        }
        self.scroll_y = next;
        self.manual_scroll = true;
        cx.stop_propagation();
        cx.notify();
    }
    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.manual_scroll = false;
        self.reveal_pending = self.reveal_in_parent;
        self.reveal_code();
        self.clear_completion();
        self.forget_block();
        self.settle_goals();
        let offset = self.clip_offset(offset);
        // The caret never rests inside an image pill.
        let offset = self.image_around(offset).map_or(offset, |range| {
            if offset - range.start <= range.end - offset {
                range.start
            } else {
                range.end
            }
        });
        self.selection = offset..offset;
        self.reversed = false;
        // Typing after a move is a new step, even back at the same offset.
        self.history.break_run();
        cx.notify();
    }
    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.manual_scroll = false;
        self.reveal_pending = self.reveal_in_parent;
        self.reveal_code();
        self.forget_block();
        self.settle_goals();
        let offset = self.clip_offset(offset);
        // A selection takes an image pill whole.
        let offset = self.outside_image(offset, offset >= self.cursor());
        self.selection = self.clip_range(self.selection.clone());
        if self.reversed {
            self.selection.start = offset;
        } else {
            self.selection.end = offset;
        }
        if self.selection.start > self.selection.end {
            self.reversed = !self.reversed;
            self.selection = self.selection.end..self.selection.start;
        }
        // Moving a selection ends a typing run, as a caret move does. The
        // one-character selection Backspace/Delete makes is no move: it keeps
        // a deleting run whole.
        if !matches!(self.edit_kind, Some((EditKind::Deleting, _))) {
            self.history.break_run();
        }
        cx.notify();
    }
    fn prev(&self, at: usize) -> usize {
        if let Some(at) = self.folded_boundary(at, true) {
            return at;
        }
        if let Some(at) = self.image_step_back(at) {
            return at;
        }
        if self.code.is_some() {
            return self.content[..at]
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(at, _)| at);
        }
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(ix, _)| (ix < at).then_some(ix))
            .unwrap_or(0)
    }
    fn next(&self, at: usize) -> usize {
        if let Some(at) = self.folded_boundary(at, false) {
            return at;
        }
        if let Some(at) = self.image_step_forward(at) {
            return at;
        }
        if self.code.is_some() {
            return self.content[at..]
                .grapheme_indices(true)
                .nth(1)
                .map_or(self.content.len(), |(next, _)| at + next);
        }
        self.content
            .grapheme_indices(true)
            .find_map(|(ix, _)| (ix > at).then_some(ix))
            .unwrap_or(self.content.len())
    }
    fn from16(&self, offset: usize) -> usize {
        from16(&self.content, offset)
    }
    fn to16(&self, offset: usize) -> usize {
        self.content[..self.clip_offset(offset)]
            .encode_utf16()
            .count()
    }
    fn range16(&self, r: Range<usize>) -> Range<usize> {
        let r = self.clip_range(r);
        self.to16(r.start)..self.to16(r.end)
    }
    fn range8(&self, r: Range<usize>) -> Range<usize> {
        self.clip_range(self.from16(r.start)..self.from16(r.end))
    }
    fn line_height(&self) -> Pixels {
        px(if self.single_line {
            self.height
        } else {
            self.line_height
        })
    }
    fn previous_word(&self) -> usize {
        if self.code.is_some() {
            return self.code_word(false);
        }
        self.content
            .unicode_word_indices()
            .rev()
            .find_map(|(start, _)| (start < self.cursor()).then_some(start))
            .unwrap_or(0)
    }
    fn next_word(&self) -> usize {
        if self.code.is_some() {
            return self.code_word(true);
        }
        self.content
            .unicode_word_indices()
            .map(|(start, word)| start + word.len())
            .find(|end| *end > self.cursor())
            .unwrap_or(self.content.len())
    }
    fn line_edge(&self, end: bool) -> usize {
        if self.code.is_some() {
            if self.word_wrap() {
                let p = self.code_position(self.cursor());
                let edge = self.code_index(point(if end { px(f32::MAX) } else { px(0.) }, p.y));
                // The first visual row of a line starts at its text.
                let starts = edge == 0 || self.content.as_bytes()[edge - 1] == b'\n';
                return if !end && starts {
                    self.code_home(edge)
                } else {
                    edge
                };
            }
            let at = self.cursor();
            return if end {
                self.content[at..]
                    .find('\n')
                    .map_or(self.content.len(), |n| at + n)
            } else {
                self.code_home(self.content[..at].rfind('\n').map_or(0, |n| n + 1))
            };
        }
        if self.single_line {
            return if end { self.content.len() } else { 0 };
        }
        let p = self.position(self.cursor());
        self.index(point(if end { px(f32::MAX) } else { px(0.) }, p.y))
    }
    fn vertical(&self, down: bool) -> usize {
        if self.code.is_some() {
            return self.code_vertical(down);
        }
        let p = self.position(self.cursor());
        let y = p.y + self.line_height() * if down { 1. } else { -1. };
        if y < px(0.) {
            0
        } else {
            self.index(point(p.x, y))
        }
    }
    fn normalized<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if (self.single_line || self.one_paragraph) && text.contains(['\r', '\n']) {
            Cow::Owned(text.replace("\r\n", " ").replace(['\r', '\n'], " "))
        } else {
            Cow::Borrowed(text)
        }
    }
    fn position(&self, at: usize) -> Point<Pixels> {
        if self.code.is_some() {
            return self.code_position(at);
        }
        let at = self.display_layout().to_display(at);
        let mut base = 0;
        let mut y = px(0.);
        for line in &self.lines {
            if at <= base + line.len() {
                return line
                    .position_for_index(at - base, self.line_height())
                    .unwrap_or_default()
                    + point(px(0.), y);
            }
            base += line.len() + 1;
            y += line.size(self.line_height()).height;
        }
        point(px(0.), y)
    }
    fn index(&self, p: Point<Pixels>) -> usize {
        // The placeholder is painted as text, but is never editable content.
        if self.content.is_empty() {
            return 0;
        }
        if self.code.is_some() {
            return self.clip_offset(self.code_index(p));
        }
        let mut base = 0;
        let mut y = p.y;
        for line in &self.lines {
            let h = line.size(self.line_height()).height;
            if y < h {
                let at = base
                    + line
                        .closest_index_for_position(point(p.x, y.max(px(0.))), self.line_height())
                        .unwrap_or_else(|ix| ix);
                let at = self.display_layout().to_source(at);
                return self.clip_offset(at);
            }
            y -= h;
            base += line.len() + 1;
        }
        self.content.len()
    }
    fn mouse_index(&self, p: Point<Pixels>) -> usize {
        self.bounds
            .map(|b| self.index(p - b.origin + point(self.scroll_x, self.scroll_y)))
            .unwrap_or(0)
            .min(self.content.len())
    }
    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        self.for_each_caret(cx, |i, cx| {
            i.move_to(
                if i.selection.is_empty() {
                    i.prev(i.cursor())
                } else {
                    i.selection.start
                },
                cx,
            )
        });
    }
    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        self.for_each_caret(cx, |i, cx| {
            i.move_to(
                if i.selection.is_empty() {
                    i.next(i.cursor())
                } else {
                    i.selection.end
                },
                cx,
            )
        });
    }
    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        if !self.column_select(0, -1, cx) {
            self.for_each_caret(cx, |i, cx| i.select_to(i.prev(i.cursor()), cx));
        }
    }
    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        if !self.column_select(0, 1, cx) {
            self.for_each_caret(cx, |i, cx| i.select_to(i.next(i.cursor()), cx));
        }
    }
    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.collapse_carets();
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx);
    }
    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.for_each_caret(cx, |i, cx| i.move_to(i.line_edge(false), cx));
    }
    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.for_each_caret(cx, |i, cx| i.move_to(i.line_edge(true), cx));
    }
    fn select_home(&mut self, _: &SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        if self.yields_navigation(cx) {
            return;
        }
        self.for_each_caret(cx, |i, cx| i.select_to(i.line_edge(false), cx));
    }
    fn select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        if self.yields_navigation(cx) {
            return;
        }
        self.for_each_caret(cx, |i, cx| i.select_to(i.line_edge(true), cx));
    }
    fn document_start(&mut self, _: &DocumentStart, _: &mut Window, cx: &mut Context<Self>) {
        if self.yields_navigation(cx) {
            return;
        }
        self.collapse_carets();
        self.move_to(0, cx);
    }
    fn document_end(&mut self, _: &DocumentEnd, _: &mut Window, cx: &mut Context<Self>) {
        if self.yields_navigation(cx) {
            return;
        }
        self.collapse_carets();
        self.move_to(self.content.len(), cx);
    }
    fn select_document_start(
        &mut self,
        _: &SelectDocumentStart,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.yields_navigation(cx) {
            return;
        }
        self.collapse_carets();
        self.select_to(0, cx);
    }
    fn select_document_end(
        &mut self,
        _: &SelectDocumentEnd,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.yields_navigation(cx) {
            return;
        }
        self.collapse_carets();
        self.select_to(self.content.len(), cx);
    }
    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.for_each_caret(cx, |i, cx| i.move_to(i.previous_word(), cx));
    }
    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.for_each_caret(cx, |i, cx| i.move_to(i.next_word(), cx));
    }
    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        if self.yields_navigation(cx) {
            return;
        }
        self.for_each_caret(cx, |i, cx| i.select_to(i.previous_word(), cx));
    }
    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        if self.yields_navigation(cx) {
            return;
        }
        self.for_each_caret(cx, |i, cx| i.select_to(i.next_word(), cx));
    }
    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        if !self.completion_step(true, cx) {
            self.for_each_caret(cx, |i, cx| i.move_to(i.vertical(false), cx));
        }
    }
    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        if !self.completion_step(false, cx) {
            self.for_each_caret(cx, |i, cx| i.move_to(i.vertical(true), cx));
        }
    }
    fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        if !self.column_select(-1, 0, cx) {
            self.for_each_caret(cx, |i, cx| i.select_to(i.vertical(false), cx));
        }
    }
    fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        if !self.column_select(1, 0, cx) {
            self.for_each_caret(cx, |i, cx| i.select_to(i.vertical(true), cx));
        }
    }
    fn delete_word_left(&mut self, _: &DeleteWordLeft, w: &mut Window, cx: &mut Context<Self>) {
        if self.has_carets() {
            self.delete_at_carets(EditKind::Other, cx, Self::previous_word);
            return;
        }
        if self.selection.is_empty() {
            self.select_to(self.previous_word(), cx);
        }
        self.replace_text_in_range(None, "", w, cx);
    }
    fn delete_word_right(&mut self, _: &DeleteWordRight, w: &mut Window, cx: &mut Context<Self>) {
        if self.has_carets() {
            self.delete_at_carets(EditKind::Other, cx, Self::next_word);
            return;
        }
        if self.selection.is_empty() {
            self.select_to(self.next_word(), cx);
        }
        self.replace_text_in_range(None, "", w, cx);
    }
    fn delete_to_home(&mut self, _: &DeleteToHome, w: &mut Window, cx: &mut Context<Self>) {
        if self.has_carets() {
            self.delete_at_carets(EditKind::Other, cx, |i| i.line_edge(false));
            return;
        }
        if self.selection.is_empty() {
            self.select_to(self.line_edge(false), cx);
        }
        self.replace_text_in_range(None, "", w, cx);
    }
    fn delete_to_end(&mut self, _: &DeleteToEnd, w: &mut Window, cx: &mut Context<Self>) {
        if self.has_carets() {
            self.delete_at_carets(EditKind::Other, cx, |i| i.line_edge(true));
            return;
        }
        if self.selection.is_empty() {
            self.select_to(self.line_edge(true), cx);
        }
        self.replace_text_in_range(None, "", w, cx);
    }
    fn backspace(&mut self, _: &Backspace, w: &mut Window, cx: &mut Context<Self>) {
        if self.has_carets() {
            self.delete_at_carets(EditKind::Deleting, cx, |i| i.prev(i.cursor()));
            return;
        }
        if self.code.is_some() && (self.code_unpair(cx) || self.code_backspace(cx)) {
            return;
        }
        if self.selection == (0..0)
            && self.inline_commands
            && Command::leading(&self.content).is_none()
            && let Some(command) = self.selected_command
        {
            cx.emit(CommandRemoved(command.name()));
            return;
        }
        if self.selection.is_empty() {
            self.edit_kind = Some((EditKind::Deleting, Some(self.cursor())));
            self.select_to(self.prev(self.cursor()), cx);
        }
        self.replace_text_in_range(None, "", w, cx);
    }
    fn delete(&mut self, _: &Delete, w: &mut Window, cx: &mut Context<Self>) {
        if self.has_carets() {
            self.delete_at_carets(EditKind::Deleting, cx, |i| i.next(i.cursor()));
            return;
        }
        if self.selection.is_empty() {
            self.edit_kind = Some((EditKind::Deleting, Some(self.cursor())));
            self.select_to(self.next(self.cursor()), cx);
        }
        self.replace_text_in_range(None, "", w, cx);
    }
    fn newline(&mut self, _: &Newline, w: &mut Window, cx: &mut Context<Self>) {
        if self.code.is_some() {
            self.new_line_below(cx);
        } else if !self.single_line && !self.one_paragraph {
            self.replace_text_in_range(None, "\n", w, cx);
        }
    }
    fn submit(&mut self, _: &Submit, w: &mut Window, cx: &mut Context<Self>) {
        if self.accept_completion_key(true, w, cx) {
            return;
        }
        if self.secondary_submit {
            if self.code.is_some() {
                self.code_enter(cx);
            } else {
                self.replace_text_in_range(None, "\n", w, cx);
            }
        } else if self.marked.is_none() {
            cx.emit(Submitted);
        }
    }
    fn submit_secondary(&mut self, _: &SubmitSecondary, _: &mut Window, cx: &mut Context<Self>) {
        if self.secondary_submit {
            if self.marked.is_none() {
                cx.emit(Submitted);
            }
        } else if self.alternate_submit {
            if self.marked.is_none() {
                cx.emit(AlternateSubmitted);
            }
        } else {
            cx.propagate();
        }
    }
    fn paste(&mut self, _: &Paste, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
            if self.has_carets() {
                self.paste_at_carets(&text.replace("\r\n", "\n"), cx);
                return;
            }
            // A pasted character is not part of a typing run.
            self.edit_kind = Some((EditKind::Other, None));
            let mut text = text.replace("\r\n", "\n");
            if self.code.is_some() && self.marked.is_none() {
                text = self.code_pasted(text);
            }
            self.replace_text_in_range(None, &text, w, cx);
        }
    }
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if self.has_carets() {
            if let Some(text) = self.carets_text() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            return;
        }
        if !self.secret && !self.selection.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selection.clone()].into(),
            ));
        }
    }
    fn cut(&mut self, _: &Cut, w: &mut Window, cx: &mut Context<Self>) {
        self.copy(&Copy, w, cx);
        if self.has_carets() {
            self.edit_each_caret(EditKind::Other, cx, |_, caret| {
                (!caret.range.is_empty()).then(|| (caret.range.clone(), String::new()))
            });
            return;
        }
        self.replace_text_in_range(None, "", w, cx);
    }
    fn mouse_down(&mut self, e: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if cfg!(target_os = "macos") && e.modifiers.control {
            self.code_right_down(e, w, cx);
            return;
        }
        #[cfg(target_os = "macos")]
        crate::traffic_lights::focus_content(w);
        if self.code_sticky_down(e, w, cx)
            || self.code_gutter_down(e, false, w, cx)
            || self.code_fold_down(e, cx)
            || self.code_scrollbar_down(e, w, cx)
            || self.code_link_down(e, w, cx)
        {
            return;
        }
        w.focus(&self.focus, cx);
        self.selecting = true;
        self.drag_position = Some(e.position);
        let ix = self.mouse_index(e.position);
        if self.code.is_some() {
            if e.modifiers.alt && e.modifiers.shift && e.click_count == 1 {
                self.selecting = false;
                self.toggle_caret_at(ix, cx);
                return;
            }
            if e.click_count == 1 && self.column_mouse_down(e.position, e.modifiers.shift, cx) {
                return;
            }
            self.collapse_carets();
        }
        if e.modifiers.shift {
            self.select_to(ix, cx)
        } else if e.click_count >= 3 {
            let start = self.content[..ix].rfind('\n').map_or(0, |i| i + 1);
            let end = self.content[ix..]
                .find('\n')
                .map_or(self.content.len(), |i| ix + i + 1);
            self.move_to(start, cx);
            self.select_to(end, cx);
        } else if e.click_count == 2 {
            let ix = self.pointed_character(e.position, ix);
            let range = if self.code.is_some() {
                self.code_block_at(ix)
                    .unwrap_or_else(|| self.code_word_at(ix))
            } else {
                self.content
                    .split_word_bound_indices()
                    .find(|(start, word)| ix >= *start && ix < start + word.len())
                    .map(|(start, word)| start..start + word.len())
                    .unwrap_or(ix..ix)
            };
            self.move_to(range.start, cx);
            self.select_to(range.end, cx);
        } else {
            self.move_to(ix, cx)
        }
    }
    /// The character under the pointer, given the caret stop nearest to it: the
    /// right half of a character is nearer to the stop after it.
    fn pointed_character(&self, p: Point<Pixels>, nearest: usize) -> usize {
        let Some(bounds) = self.bounds.filter(|_| self.code.is_none()) else {
            return nearest;
        };
        let p = p - bounds.origin + point(self.scroll_x, self.scroll_y);
        let stop = self.position(nearest);
        let on_stop_row = p.y >= stop.y && p.y < stop.y + self.line_height();
        if (on_stop_row && p.x < stop.x) || nearest == self.content.len() {
            self.prev(nearest)
        } else {
            nearest
        }
    }
    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.end_drag();
        self.code_scrollbar_up();
    }
    fn mouse_move(&mut self, e: &MouseMoveEvent, w: &mut Window, cx: &mut Context<Self>) {
        self.code_hover(e, cx);
        self.code_sticky_hover(e, cx);
        self.code_scrollbar_move(e, cx);
        self.code_pointer(e, w, cx);
    }
    fn end_drag(&mut self) {
        self.selecting = false;
        self.drag_position = None;
        self.autoscroll = None;
    }
    /// Extends a drag selection wherever the pointer goes, not only while it
    /// hovers the field, and keeps scrolling while it is held past an edge.
    fn drag_move(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.selecting {
            return;
        }
        if e.pressed_button != Some(MouseButton::Left) {
            self.end_drag();
            return;
        }
        self.drag_position = Some(e.position);
        self.drag_select(cx);
        if self.autoscroll.is_none() && self.drag_overshoot() != px(0.) {
            self.autoscroll = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(16))
                        .await;
                    if !this
                        .update(cx, |input, cx| input.autoscroll_step(cx))
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            }));
        }
    }
    /// Selects up to the pointer, pinned inside the viewport so the selection
    /// follows the scroll instead of jumping ahead of it.
    fn drag_select(&mut self, cx: &mut Context<Self>) {
        let (Some(p), Some(b)) = (self.drag_position, self.bounds) else {
            return;
        };
        let y = p.y.max(b.top()).min(b.bottom() - px(1.));
        if self.column_drag(point(p.x, y), cx) {
            return;
        }
        self.select_to(self.mouse_index(point(p.x, y)), cx);
    }
    /// How far the dragging pointer is above (negative) or below the field.
    fn drag_overshoot(&self) -> Pixels {
        match (self.drag_position, self.bounds) {
            _ if self.single_line => px(0.),
            (Some(p), Some(b)) if p.y < b.top() => p.y - b.top(),
            (Some(p), Some(b)) if p.y > b.bottom() => p.y - b.bottom(),
            _ => px(0.),
        }
    }
    fn max_scroll_y(&self) -> Pixels {
        if self.code.is_some() {
            return self.code_max_scroll_y();
        }
        let total = self
            .lines
            .iter()
            .map(|line| line.size(self.line_height()).height)
            .fold(px(0.), |a, b| a + b);
        (total - self.bounds.map_or(px(0.), |b| b.size.height)).max(px(0.))
    }
    fn autoscroll_step(&mut self, cx: &mut Context<Self>) -> bool {
        let overshoot = self.drag_overshoot().as_f32();
        let max = self.max_scroll_y();
        if !self.selecting || overshoot == 0. || max <= px(0.) {
            self.autoscroll = None;
            return false;
        }
        // Speed grows with distance past the edge, like native text views.
        let limit = self.line_height * 3.;
        let step = (overshoot / 4.).clamp(-limit, limit);
        let step = if step.abs() < 1. { step.signum() } else { step };
        self.scroll_y = (self.scroll_y + px(step)).max(px(0.)).min(max);
        self.user_scroll = self.user_scroll.wrapping_add(1);
        self.drag_select(cx);
        true
    }
}
/// GPUI only delivers `on_mouse_move` while the field is hovered, so a drag
/// selection listens at the window level until the button is released.
fn paint_drag_listener(input: &Entity<Input>, w: &mut Window, cx: &App) {
    if !input.read(cx).selecting {
        return;
    }
    let input = input.clone();
    w.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
        if phase == gpui::DispatchPhase::Capture {
            input.update(cx, |input, cx| input.drag_move(e, cx));
        }
    });
}
fn from16(text: &str, offset: usize) -> usize {
    let mut units = 0;
    for (byte, ch) in text.char_indices() {
        if units + ch.len_utf16() > offset {
            return byte;
        }
        units += ch.len_utf16();
    }
    text.len()
}

impl EntityInputHandler for Input {
    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        !self.read_only
    }
    fn text_input_configuration(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::TextInputConfiguration {
        let enabled = !self.secret
            && !self.single_line
            && self.inline_commands
            && self.code.is_none()
            && cx
                .try_global::<crate::settings::Preferences>()
                .is_some_and(|p| p.autocorrect);
        gpui::TextInputConfiguration {
            autocorrect: enabled,
            suggestions: enabled,
            ..Default::default()
        }
    }

    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let r = self.range8(r);
        *actual = Some(self.range16(r.clone()));
        Some(if self.secret {
            "*".repeat(self.content[r].encode_utf16().count())
        } else {
            self.content[r].into()
        })
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range16(self.selection.clone()),
            reversed: self.reversed,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.clone().map(|r| self.range16(r))
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.emit(Changed);
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edit_kind = self.edit_kind.take();
        if self.read_only {
            return;
        }
        if self.has_carets() {
            // Typing goes to every caret; an IME or a given range, to one.
            if r.is_none() && self.marked.is_none() {
                self.type_at_carets(text, edit_kind.map(|(kind, _)| kind), cx);
                return;
            }
            self.collapse_carets();
        }
        if self.code.is_some()
            && r.is_none()
            && edit_kind.is_none()
            && self.marked.is_none()
            && self.code_pair(text, w, cx)
        {
            return;
        }
        self.manual_scroll = false;
        self.reveal_pending = self.reveal_in_parent;
        let mut r = self.replacement_range(r);
        let mut corrected = None;
        if self.inline_commands
            && !self.single_line
            && self.code.is_none()
            && self.marked.is_none()
            && r.start == r.end
            && text.len() == 1
            && text.chars().all(char::is_whitespace)
            && cx
                .try_global::<crate::settings::Preferences>()
                .is_some_and(|p| p.autocorrect)
        {
            let start = self.content[..r.start]
                .rfind(|c: char| !c.is_alphabetic())
                .map_or(0, |ix| {
                    ix + self.content[ix..].chars().next().unwrap().len_utf8()
                });
            let word = &self.content[start..r.start];
            if word.len() >= 2
                && (start == 0
                    || self.content[..start]
                        .chars()
                        .next_back()
                        .is_some_and(char::is_whitespace))
                && let Some(value) = spelling::correction(word)
            {
                r.start = start;
                corrected = Some(format!("{value}{text}"));
            }
        }
        let text = corrected.as_deref().unwrap_or(text);
        let mut typed = false;
        let previous_command = self
            .inline_commands
            .then(|| Command::leading(&self.content))
            .flatten();
        let normalized = self.normalized(text);
        if self.code.is_some() && !self.accept_code_edit(&r, &normalized, cx) {
            return;
        }
        let mut normalized = normalized.into_owned();
        if let Some(limit) = self.max_chars {
            let remaining = limit.saturating_sub(
                self.content[..r.start].encode_utf16().count()
                    + self.content[r.end..].encode_utf16().count(),
            );
            normalized = limit_utf16(&normalized, remaining);
        }
        let text = bounded(
            &normalized,
            (if self.code.is_some() {
                socode_core::files::document::MAX_TEXT_BYTES
            } else {
                MAX_BYTES
            })
            .saturating_sub(self.content.len() - (r.end - r.start)),
        );
        if !r.is_empty() || !text.is_empty() {
            let kind = match edit_kind {
                Some((kind, caret)) => {
                    // Undo puts the caret back, not the one-character
                    // selection Backspace/Delete makes to remove it.
                    if let Some(caret) = caret {
                        self.selection = caret..caret;
                    }
                    kind
                }
                None if corrected.is_none()
                    && r.is_empty()
                    && !text.contains('\n')
                    && text.graphemes(true).count() == 1 =>
                {
                    EditKind::Typing
                }
                None => EditKind::Other,
            };
            typed = kind == EditKind::Typing;
            self.record_undo(kind, &r, r.start + text.len(), cx);
        }
        self.map_code_folds(&r, text.len());
        self.content = format!(
            "{}{}{}",
            &self.content[..r.start],
            text,
            &self.content[r.end..]
        )
        .into();
        let end = r.start + text.len();
        self.code_changed();
        self.selection = end..end;
        self.reversed = false;
        self.marked = None;
        self.command_removed(previous_command, cx);
        self.code_typed(text, w, cx);
        cx.emit(Changed);
        if typed && self.code.is_some() {
            self.code_reindent(cx);
        }
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        self.collapse_carets();
        self.manual_scroll = false;
        self.reveal_pending = self.reveal_in_parent;
        let r = self.replacement_range(r);
        let normalized = self.normalized(text);
        if self.code.is_some() && !self.accept_code_edit(&r, &normalized, cx) {
            return;
        }
        let mut normalized = normalized.into_owned();
        if let Some(limit) = self.max_chars {
            let remaining = limit.saturating_sub(
                self.content[..r.start].encode_utf16().count()
                    + self.content[r.end..].encode_utf16().count(),
            );
            normalized = limit_utf16(&normalized, remaining);
        }
        self.record_undo(EditKind::Other, &r, r.start, cx);
        let text = bounded(
            &normalized,
            (if self.code.is_some() {
                socode_core::files::document::MAX_TEXT_BYTES
            } else {
                MAX_BYTES
            })
            .saturating_sub(self.content.len() - (r.end - r.start)),
        );
        self.map_code_folds(&r, text.len());
        self.content = format!(
            "{}{}{}",
            &self.content[..r.start],
            text,
            &self.content[r.end..]
        )
        .into();
        let text = text.to_owned();
        self.code_changed();
        self.marked = (!text.is_empty()).then_some(r.start..r.start + text.len());
        let selection = selection
            .map(|s| r.start + from16(&text, s.start)..r.start + from16(&text, s.end))
            .unwrap_or(r.start + text.len()..r.start + text.len());
        self.selection = self.clip_range(selection);
        self.reversed = false;
        cx.emit(Changed);
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let r = self.range8(r);
        let origin =
            self.bounds?.origin + self.position(r.start) - point(self.scroll_x, self.scroll_y);
        Some(Bounds::new(origin, size(px(2.), self.line_height())))
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.to16(self.mouse_index(p)))
    }
}
fn limit_utf16(text: &str, units: usize) -> String {
    let mut used = 0;
    text.chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= units
        })
        .collect()
}
fn bounded(text: &str, max: usize) -> &str {
    let mut n = max.min(text.len());
    while !text.is_char_boundary(n) {
        n -= 1;
    }
    &text[..n]
}

struct InputElement {
    input: Entity<Input>,
}
struct PaintState {
    lines: Vec<WrappedLine>,
    scroll: Point<Pixels>,
    layout: DisplayLayout,
}
impl IntoElement for InputElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for InputElement {
    type RequestLayoutState = ();
    type PrepaintState = PaintState;
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let i = self.input.read(cx);
        if i.single_line || i.content.is_empty() {
            style.size.height = px(i.height).into();
            return (w.request_layout(style, [], cx), ());
        }
        // Grow with the wrapped draft, like the auto-resizing textarea.
        let (text, _) = i.display_text();
        let font_size = px(i.font_size);
        let (line_height, min_height, max_height) = (i.line_height, i.min_height, i.max_height);
        let font = w.text_style().font();
        let layout = w.request_measured_layout(style, move |known, available, w, _| {
            let width = known.width.or(match available.width {
                AvailableSpace::Definite(width) => Some(width),
                _ => None,
            });
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                color: Hsla::default(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let height = w
                .text_system()
                .shape_text(text.clone(), font_size, &[run], width.map(wrap_width), None)
                .map(|lines| {
                    lines
                        .iter()
                        .map(|line| line.size(px(line_height)).height)
                        .fold(px(0.), |a, b| a + b)
                })
                .unwrap_or_default();
            size(
                width.unwrap_or_default(),
                height.max(px(min_height)).min(px(max_height)),
            )
        });
        (layout, ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) -> PaintState {
        let i = self.input.read(cx);
        let style = w.text_style();
        let placeholder = i.content.is_empty();
        let (text, layout) = i.display_text();
        let command = layout.command;
        let run = TextRun {
            len: text.len(),
            font: style.font(),
            color: match (placeholder, i.placeholder_alpha) {
                // Re-ink every paint so a theme switch never strands the
                // placeholder in the previous theme's color.
                (true, Some(alpha)) => crate::theme::content(alpha),
                // `.composer-field::placeholder`: content ink at 40%.
                (true, None) if !i.single_line => crate::theme::content(0.4),
                _ => style.color,
            },
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let to_display = |at| layout.to_display(at);
        // Mentions read as plain ink beside their icon; other tokens take the accent.
        let highlights: Vec<_> = if placeholder {
            Vec::new()
        } else {
            i.composer_tokens
                .iter()
                .filter(|range| {
                    range.end <= i.content.len()
                        && i.content.is_char_boundary(range.start)
                        && i.content.is_char_boundary(range.end)
                })
                .map(|range| {
                    let mention = layout.mentions.iter().any(|(at, _)| *at == range.start);
                    (to_display(range.start)..to_display(range.end), mention)
                })
                .collect()
        };
        let marked = i
            .marked
            .as_ref()
            .map(|range| to_display(range.start)..to_display(range.end));
        let mut boundaries = vec![0, text.len()];
        for range in highlights
            .iter()
            .map(|(range, _)| range)
            .chain(marked.iter())
        {
            boundaries.extend([range.start, range.end]);
        }
        if let Some(command) = command {
            boundaries.extend([command.icon_range().end, command.name_range().end]);
        }
        let pills: Vec<_> = if placeholder {
            Vec::new()
        } else {
            layout.image_pills().map(|(pill, _)| pill).collect()
        };
        for pill in &pills {
            boundaries.extend([pill.start, pill.end]);
        }
        boundaries.retain(|at| *at <= text.len());
        boundaries.sort_unstable();
        boundaries.dedup();
        let runs: Vec<_> = boundaries
            .windows(2)
            .filter(|pair| pair[0] < pair[1])
            .map(|pair| {
                let at = pair[0];
                let color = if command.is_some_and(|c| c.icon_range().contains(&at)) {
                    crate::theme::content(0.)
                } else if let Some(command) = command.filter(|c| c.name_range().contains(&at)) {
                    command.mode.color()
                } else if pills.iter().any(|pill| pill.contains(&at)) {
                    crate::theme::content(0.8)
                } else if let Some((_, mention)) =
                    highlights.iter().find(|(range, _)| range.contains(&at))
                {
                    if *mention {
                        crate::theme::content(1.)
                    } else {
                        crate::theme::accent_color()
                    }
                } else {
                    run.color
                };
                TextRun {
                    len: pair[1] - at,
                    color,
                    underline: marked
                        .as_ref()
                        .filter(|range| range.contains(&at))
                        .map(|_| UnderlineStyle {
                            color: Some(style.color),
                            thickness: px(1.),
                            wavy: false,
                        }),
                    ..run.clone()
                }
            })
            .collect();
        let lines: Vec<_> = w
            .text_system()
            .shape_text(
                text,
                px(i.font_size),
                &runs,
                (!i.single_line).then(|| wrap_width(bounds.size.width)),
                None,
            )
            .unwrap_or_default()
            .into_iter()
            .collect();
        // Compute caret position against the new layout before choosing scroll.
        let cursor = to_display(i.cursor());
        let mut base = 0;
        let mut y = px(0.);
        let line_height = i.line_height();
        let mut caret = point(px(0.), px(0.));
        for line in &lines {
            if cursor <= base + line.len() {
                caret = line
                    .position_for_index(cursor - base, line_height)
                    .unwrap_or_default()
                    + point(px(0.), y);
                break;
            }
            base += line.len() + 1;
            y += line.size(line_height).height;
        }
        // Single-line fields never wrap or scroll vertically. In particular,
        // a line taller than its viewport used to alternate between 0 and 2 px
        // on every repaint, making even the empty placeholder visibly jump.
        let scroll_y = if i.manual_scroll {
            i.scroll_y
        } else if i.single_line || caret.y < i.scroll_y {
            caret.y
        } else if caret.y + line_height > i.scroll_y + bounds.size.height {
            caret.y + line_height - bounds.size.height
        } else {
            i.scroll_y
        };
        let content_height = lines
            .iter()
            .map(|line| line.size(line_height).height)
            .fold(px(0.), |a, b| a + b);
        let scroll_y = scroll_y.min((content_height - bounds.size.height).max(px(0.)));
        let scroll_x = if !i.single_line || placeholder {
            px(0.)
        } else if caret.x < i.scroll_x {
            caret.x
        } else if caret.x + px(2.) > i.scroll_x + bounds.size.width {
            (caret.x + px(2.) - bounds.size.width).max(px(0.))
        } else {
            i.scroll_x
        };
        let pending = i.reveal_pending;
        let reveal = pending && i.focus.is_focused(w);
        if reveal {
            w.request_autoscroll(Bounds::new(
                bounds.origin + caret - point(scroll_x, scroll_y + px(8.)),
                size(px(2.), line_height + px(16.)),
            ));
        }
        // Consume the request once. Repainting or manually scrolling a focused
        // document must not keep snapping back to its last caret position.
        if pending {
            self.input
                .update(cx, |input, _| input.reveal_pending = false);
        }
        PaintState {
            lines,
            scroll: point(scroll_x, scroll_y),
            layout,
        }
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        state: &mut PaintState,
        w: &mut Window,
        cx: &mut App,
    ) {
        paint_drag_listener(&self.input, w, cx);
        let i = self.input.read(cx);
        let focus = i.focus.clone();
        let to_display = |at| state.layout.to_display(at);
        let selection = to_display(i.selection.start)..to_display(i.selection.end);
        let cursor = to_display(i.cursor());
        let line_height = i.line_height();
        let center_offset = if i.centered && i.single_line {
            (bounds.size.width
                - state
                    .lines
                    .first()
                    .map(|line| line.size(line_height).width)
                    .unwrap_or_default())
            .max(px(0.))
                / 2.
        } else {
            px(0.)
        };
        w.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        w.with_content_mask(Some(ContentMask { bounds }), |w| {
            let mut base = 0;
            let x = bounds.left() - state.scroll.x + center_offset;
            let mut y = bounds.top() - state.scroll.y;
            for line in &state.lines {
                let height = line.size(line_height).height;
                if y + height >= bounds.top() && y < bounds.bottom() {
                    let start = selection.start.saturating_sub(base).min(line.len());
                    let end = selection.end.saturating_sub(base).min(line.len());
                    if start < end {
                        let a = line
                            .position_for_index(start, line_height)
                            .unwrap_or_default();
                        let b = line
                            .position_for_index(end, line_height)
                            .unwrap_or_default();
                        let mut sy = a.y;
                        while sy <= b.y {
                            let left = if sy == a.y { a.x } else { px(0.) };
                            let right = if sy == b.y { b.x } else { bounds.size.width };
                            w.paint_quad(fill(
                                Bounds::new(
                                    point(x + left, y + sy),
                                    size((right - left).max(px(1.)), line_height),
                                ),
                                crate::theme::text_selection(),
                            ));
                            sy += line_height;
                        }
                    }
                    let painted = image_pills::PaintedLine {
                        line,
                        base,
                        origin: point(x, y),
                        line_height,
                    };
                    image_pills::paint_pills(&state.layout, &painted, true, w, cx);
                    let _ = line.paint(point(x, y), line_height, TextAlign::Left, None, w, cx);
                    image_pills::paint_pills(&state.layout, &painted, false, w, cx);
                    for (source, icon) in &state.layout.mentions {
                        let at = to_display(*source);
                        if at < base || at >= base + line.len() {
                            continue;
                        }
                        // Centered in the em blank; the thin blank after it is the gap.
                        let (Some(a), Some(b)) = (
                            line.position_for_index(at - base, line_height),
                            line.position_for_index(at + mention::ICON_LEN - base, line_height),
                        ) else {
                            continue;
                        };
                        let side = px(mention::ICON_SIDE);
                        let icon_bounds = Bounds::new(
                            point(
                                x + (a.x + b.x.max(a.x)) / 2. - side / 2.,
                                y + a.y + (line_height - side) / 2.,
                            ),
                            size(side, side),
                        );
                        match icon {
                            MentionIcon::File(asset) => {
                                if let Some(Ok(image)) = w.use_asset::<ImgResourceLoader>(
                                    &Resource::Embedded(asset.clone()),
                                    cx,
                                ) {
                                    let _ = w.paint_image(
                                        bounds,
                                        icon_bounds,
                                        Default::default(),
                                        image,
                                        0,
                                        false,
                                    );
                                }
                            }
                            MentionIcon::Note => {
                                let _ = w.paint_svg(
                                    icon_bounds,
                                    "note".into(),
                                    None,
                                    Default::default(),
                                    crate::theme::accent_color(),
                                    cx,
                                );
                            }
                        }
                    }
                    if focus.is_focused(w)
                        && selection.is_empty()
                        && cursor >= base
                        && cursor <= base + line.len()
                    {
                        let p = line
                            .position_for_index(cursor - base, line_height)
                            .unwrap_or_default();
                        w.paint_quad(fill(
                            Bounds::new(point(x + p.x, y + p.y), size(CARET_WIDTH, line_height)),
                            crate::theme::content(1.),
                        ));
                    }
                }
                base += line.len() + 1;
                y += height;
            }
            if let Some(command) = state.layout.command {
                let icon_bounds = Bounds::new(
                    bounds.origin
                        + point(
                            -state.scroll.x,
                            (line_height - px(14.)) / 2. - state.scroll.y,
                        ),
                    size(px(14.), px(14.)),
                );
                let _ = w.paint_svg(
                    icon_bounds,
                    command.mode.icon().into(),
                    None,
                    Default::default(),
                    command.mode.color(),
                    cx,
                );
            }
        });
        self.input.update(cx, |i, _| {
            i.lines = std::mem::take(&mut state.lines);
            i.bounds = Some(Bounds::new(
                bounds.origin + point(center_offset, px(0.)),
                bounds.size,
            ));
            i.scroll_x = state.scroll.x;
            i.scroll_y = state.scroll.y;
        });
    }
}
impl Render for Input {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_code_overlays(window, cx);
        div()
            .id("native-composer")
            .relative()
            .role(if self.single_line || self.one_paragraph {
                Role::TextInput
            } else {
                Role::MultilineTextInput
            })
            .aria_label(self.label.clone())
            .aria_value(if self.secret {
                "*".repeat(self.content.chars().count()).into()
            } else {
                self.content.clone()
            })
            .tab_index(0)
            .w_full()
            .min_w_0()
            .key_context(if self.code.is_some() {
                "Composer CodeEditor"
            } else {
                "Composer"
            })
            .when(self.code.is_some(), |d| {
                d.h_full().font_family(crate::fonts::mono())
            })
            .track_focus(&self.focus)
            .cursor(if self.code_rail_hovered() {
                CursorStyle::Arrow
            } else if self.code_link_hovered() || self.code_sticky_hovered() {
                CursorStyle::PointingHand
            } else {
                CursorStyle::IBeam
            })
            .on_action(cx.listener(Self::go_to_definition))
            .on_action(cx.listener(Self::find_usages))
            .on_action(cx.listener(Self::show_hover))
            .on_action(cx.listener(Self::show_signature))
            .on_action(cx.listener(Self::show_context_actions))
            .on_action(cx.listener(Self::rename_symbol))
            .on_action(cx.listener(Self::go_to_declaration))
            .on_action(cx.listener(Self::go_to_type_definition))
            .on_action(cx.listener(Self::go_to_implementation))
            .on_action(cx.listener(Self::code_actions_of_kind))
            .on_action(cx.listener(Self::expand_selection))
            .on_action(cx.listener(Self::shrink_selection))
            .on_action(cx.listener(Self::duplicate_line))
            .on_action(cx.listener(Self::join_lines))
            .on_action(cx.listener(Self::reindent_lines))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::select_page_up))
            .on_action(cx.listener(Self::select_page_down))
            .on_action(cx.listener(Self::match_bracket))
            .on_action(cx.listener(Self::delete_line))
            .on_action(cx.listener(Self::new_line_above))
            .on_action(cx.listener(Self::move_line_up))
            .on_action(cx.listener(Self::move_line_down))
            .on_action(cx.listener(Self::toggle_column_selection))
            .on_action(cx.listener(Self::add_caret_above))
            .on_action(cx.listener(Self::add_caret_below))
            .on_action(cx.listener(Self::select_next_occurrence))
            .on_action(cx.listener(Self::select_all_occurrences))
            .on_modifiers_changed(cx.listener(Self::code_modifiers))
            .on_action(cx.listener(Self::start_completion))
            .on_action(cx.listener(Self::dismiss_completion))
            .on_action(cx.listener(Self::fold))
            .on_action(cx.listener(Self::unfold))
            .on_action(cx.listener(Self::fold_all))
            .on_action(cx.listener(Self::unfold_all))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::outdent))
            .on_action(cx.listener(Self::toggle_comment))
            .on_scroll_wheel(cx.listener(Self::scroll))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::document_start))
            .on_action(cx.listener(Self::document_end))
            .on_action(cx.listener(Self::select_document_start))
            .on_action(cx.listener(Self::select_document_end))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_word_right))
            .on_action(cx.listener(Self::delete_to_home))
            .on_action(cx.listener(Self::delete_to_end))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::submit_secondary))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::code_right_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !hovered {
                    this.code_pointer_left(cx);
                }
            }))
            .child(if self.code.is_some() {
                code::CodeElement { input: cx.entity() }.into_any_element()
            } else {
                InputElement { input: cx.entity() }.into_any_element()
            })
            .children(self.code_tooltip())
            .children(self.completion_popup(cx))
            .children(self.hunk_actions(cx))
            .children(self.code_popovers(cx))
            .children(self.refactor_popovers(cx))
            .children(self.editing_menu(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn mention_tokens_pick_their_file_icon() {
        let asset = |token| match MentionIcon::of(token) {
            Some(MentionIcon::File(asset)) => asset.to_string(),
            Some(MentionIcon::Note) => "note".into(),
            None => String::new(),
        };
        assert_eq!(asset("@src/main.rs"), "mi/rust.svg");
        assert_eq!(asset("@\"docs/My Notes.md\""), "mi/markdown.svg");
        assert_eq!(asset("@note/todo"), "note");
        assert_eq!(asset("/plan"), "");
    }
    #[::core::prelude::v1::test]
    fn mention_slots_map_offsets_both_ways() {
        let source = "see @a.rs and @b.md";
        let layout = DisplayLayout::new(
            None,
            vec![(4, MentionIcon::Note), (14, MentionIcon::Note)],
            Vec::new(),
        );
        let display = layout.apply(source.into());
        assert_eq!(
            display.as_ref(),
            "see \u{2003}\u{2009}a.rs and \u{2003}\u{2009}b.md"
        );
        for at in 0..=source.len() {
            assert_eq!(layout.to_source(layout.to_display(at)), at);
        }
        // Clicking inside a blank lands on the nearer side of its `@`.
        assert_eq!(layout.to_source(4 + 3), 4);
        assert_eq!(layout.to_source(4 + 6), 5);
    }
    #[::core::prelude::v1::test]
    fn image_pills_are_atoms_in_the_shaped_text() {
        let source = "a [Image #1] @x.rs [Image #2]";
        let layout = DisplayLayout::new(
            None,
            vec![(13, MentionIcon::Note)],
            vec![(2..12, 1), (19..29, 2)],
        );
        let display = layout.apply(source.into());
        let pill = |n: usize| {
            format!(
                "{0}\u{a0}\u{a0}\u{a0}\u{a0}Image\u{a0}#{n}{0}",
                mention::PILL_PAD
            )
        };
        assert_eq!(
            display.as_ref(),
            format!("a {} \u{2003}\u{2009}x.rs {}", pill(1), pill(2))
        );
        // Offsets outside pills survive the round trip; inside, they snap.
        for at in (0..=2).chain(12..=19).chain([29]) {
            assert_eq!(layout.to_source(layout.to_display(at)), at, "{at}");
        }
        assert_eq!(layout.to_display(3), layout.to_display(2));
        assert_eq!(layout.to_display(11), layout.to_display(12));
        let (first, icon) = layout.image_pills().next().unwrap();
        assert_eq!(&display[first.clone()], pill(1));
        assert_eq!(icon.start, first.start + mention::PILL_PAD.len());
        assert_eq!(layout.to_source(first.start + 1), 2);
        assert_eq!(layout.to_source(first.end - 1), 12);
    }
    #[::core::prelude::v1::test]
    fn utf16_and_bounded_paste_respect_unicode() {
        assert_eq!(from16("a🙂漢", 1), 1);
        assert_eq!(from16("a🙂漢", 2), 1);
        assert_eq!(from16("a🙂漢", 3), 5);
        assert_eq!(bounded("🙂a", 3), "");
    }
}

#[cfg(test)]
mod native_input_tests {
    use super::*;
    use gpui::{TestAppContext, WindowBounds, WindowHandle, WindowOptions};

    fn field(cx: &mut TestAppContext, single_line: bool) -> WindowHandle<Input> {
        let window = cx.update(|cx| {
            bind(cx);
            crate::popover::bind(cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(260.), px(100.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(if single_line {
                        Input::search
                    } else {
                        Input::new
                    })
                },
            )
            .unwrap()
        });
        window
            .update(cx, |input, w, cx| w.focus(&input.focus, cx))
            .unwrap();
        cx.refresh().unwrap();
        window
    }
    #[gpui::test]
    fn context_menu_preserves_selection_copies_pastes_and_restores_focus(cx: &mut TestAppContext) {
        let window = field(cx, false);
        replace(window, "hello world", cx);
        window
            .update(cx, |input, _, cx| input.select_range(0..5, cx))
            .unwrap();
        cx.refresh().unwrap();
        let position = window
            .update(cx, |input, _, _| input.position(2) + point(px(0.), px(8.)))
            .unwrap();
        cx.update_window(window.into(), |_, w, cx| {
            w.dispatch_event(
                gpui::PlatformInput::MouseDown(MouseDownEvent {
                    position,
                    button: MouseButton::Right,
                    modifiers: Default::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
        })
        .unwrap();
        cx.refresh().unwrap();
        window
            .update(cx, |input, _, _| {
                assert!(input.context_menu.is_some());
                assert_eq!(input.selection, 0..5);
                assert!(!input.selecting);
            })
            .unwrap();
        // Undo, Redo, Cut, then Copy. Exercise the real menu's keyboard path.
        cx.simulate_keystrokes(window.into(), "down down down enter");
        cx.run_until_parked();
        window
            .update(cx, |input, w, cx| {
                assert!(input.context_menu.is_none());
                assert!(input.focus.is_focused(w));
                assert_eq!(
                    cx.read_from_clipboard().unwrap().text().as_deref(),
                    Some("hello")
                );
                assert_eq!(input.content.as_ref(), "hello world");
                cx.write_to_clipboard(ClipboardItem::new_string("replacement".into()));
                input.open_context_menu(
                    &MouseDownEvent {
                        position,
                        button: MouseButton::Right,
                        ..Default::default()
                    },
                    w,
                    cx,
                );
            })
            .unwrap();
        cx.refresh().unwrap();
        cx.simulate_keystrokes(window.into(), "down down down down enter");
        cx.run_until_parked();
        window
            .update(cx, |input, w, _| {
                assert_eq!(input.content.as_ref(), "replacement world");
                assert!(input.focus.is_focused(w));
            })
            .unwrap();
    }

    #[cfg(target_os = "macos")]
    #[gpui::test]
    fn modified_backspace_deletes_as_a_macos_text_view_does(cx: &mut TestAppContext) {
        let window = field(cx, false);
        let input = window.root(cx).unwrap();
        // Each row is the text NSTextView leaves for the same key from the same caret.
        for (key, expected) in [
            ("shift-backspace", "one wo\nthree four"),
            ("ctrl-backspace", "one wo\nthree four"),
            ("ctrl-shift-backspace", "one wo\nthree four"),
            ("alt-shift-backspace", "one wo\nthree four"),
            ("ctrl-alt-shift-backspace", "one wo\nthree four"),
            ("cmd-shift-backspace", "wo\nthree four"),
        ] {
            replace(window, "one two\nthree four", cx);
            window
                .update(cx, |i, _, cx| i.select_range(5..5, cx))
                .unwrap();
            cx.refresh().unwrap();
            cx.simulate_keystrokes(window.into(), key);
            assert_eq!(
                input.read_with(cx, |i, _| i.content.to_string()),
                expected,
                "{key}"
            );
        }
    }

    #[gpui::test]
    fn context_menu_moves_caret_outside_selection_and_escape_preserves_text(
        cx: &mut TestAppContext,
    ) {
        let window = field(cx, true);
        replace(window, "hello world", cx);
        window
            .update(cx, |input, w, cx| {
                input.select_range(0..2, cx);
                input.open_context_menu(
                    &MouseDownEvent {
                        position: input.position(8) + point(px(0.), px(8.)),
                        button: MouseButton::Right,
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                assert_eq!(input.selection, 8..8);
            })
            .unwrap();
        cx.refresh().unwrap();
        cx.simulate_keystrokes(window.into(), "escape");
        cx.run_until_parked();
        window
            .update(cx, |input, w, _| {
                assert!(input.context_menu.is_none());
                assert!(input.focus.is_focused(w));
                assert_eq!(input.content.as_ref(), "hello world");
            })
            .unwrap();
    }

    #[gpui::test]
    fn double_click_takes_the_word_under_the_pointer_and_triple_click_the_line_break(
        cx: &mut TestAppContext,
    ) {
        let window = field(cx, false);
        let input = window.root(cx).unwrap();
        replace(window, "alpha beta\ngamma", cx);
        // Clicks `across` of the way through the character at `at`, or past the line's end.
        let click = |at: usize, across: f32, click_count: usize, cx: &mut TestAppContext| {
            window
                .update(cx, |i, w, cx| {
                    let bounds = i.bounds.unwrap();
                    let start = i.position(at);
                    let end = i.position(i.next(at));
                    let x = if across > 1. {
                        bounds.size.width - px(2.)
                    } else {
                        start.x + (end.x - start.x) * across
                    };
                    let position = bounds.origin + point(x, start.y + i.line_height() / 2.);
                    for click_count in 1..=click_count {
                        i.mouse_down(
                            &MouseDownEvent {
                                position,
                                click_count,
                                ..Default::default()
                            },
                            w,
                            cx,
                        );
                        i.end_drag();
                    }
                })
                .unwrap();
            selected(&input, cx)
        };
        assert_eq!(click(4, 0.25, 2, cx), "alpha");
        assert_eq!(click(4, 0.75, 2, cx), "alpha");
        assert_eq!(click(5, 0.75, 2, cx), " ");
        assert_eq!(click(13, 2., 2, cx), "gamma");
        assert_eq!(click(2, 0.5, 3, cx), "alpha beta\n");
        assert_eq!(click(13, 0.5, 3, cx), "gamma");
    }

    #[gpui::test]
    fn bounded_textarea_wheel_scroll_survives_repaint_and_typing_reveals_caret(
        cx: &mut TestAppContext,
    ) {
        let window = field(cx, false);
        window
            .update(cx, |input, _, cx| {
                input.height = 60.;
                input.min_height = 60.;
                input.max_height = 60.;
                input.set_text("Read each line of these instructions.\n".repeat(30), cx);
            })
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        let (before, position) = window
            .update(visual, |input, _, _| {
                (input.scroll_y, input.bounds.unwrap().center())
            })
            .unwrap();
        assert!(before > px(80.));
        visual.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(80.))),
            modifiers: Default::default(),
            touch_phase: gpui::TouchPhase::Moved,
        });
        visual.run_until_parked();
        let scrolled = window
            .update(visual, |input, _, _| {
                assert!(input.manual_scroll);
                input.scroll_y
            })
            .unwrap();
        assert!(scrolled < before);
        window.update(visual, |_, _, cx| cx.notify()).unwrap();
        visual.run_until_parked();
        assert_eq!(
            window.update(visual, |input, _, _| input.scroll_y).unwrap(),
            scrolled
        );
        visual.simulate_input("Additional instruction");
        visual.run_until_parked();
        window
            .update(visual, |input, _, _| {
                assert!(!input.manual_scroll);
                assert!(input.scroll_y > scrolled);
            })
            .unwrap();
    }
    #[gpui::test]
    fn bounded_textarea_select_start_keeps_scroll_at_top(cx: &mut TestAppContext) {
        let window = field(cx, false);
        window
            .update(cx, |input, _, cx| {
                input.height = 60.;
                input.min_height = 60.;
                input.max_height = 60.;
                input.set_text("Read each line of these instructions.\n".repeat(30), cx);
                input.select_range(0..0, cx);
            })
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        window
            .update(visual, |input, _, _| {
                assert_eq!(input.scroll_y, px(0.));
                assert_eq!(input.selection, 0..0);
            })
            .unwrap();
    }
    #[gpui::test]
    fn clicking_the_last_character_of_a_line_puts_the_caret_on_its_nearer_side(
        cx: &mut TestAppContext,
    ) {
        let window = field(cx, false);
        replace(window, "alpha beta\ngamma", cx);
        for (at, across, shift, expected) in [
            (9, 0.25, false, 9..9),
            (9, 0.75, false, 10..10),
            (15, 0.25, false, 15..15),
            (15, 0.75, false, 16..16),
            (9, 0.25, true, 0..9),
        ] {
            window
                .update(cx, |i, w, cx| {
                    if shift {
                        i.select_range(0..0, cx);
                    }
                    let start = i.position(at);
                    let end = i.position(i.next(at));
                    let width = if end.y == start.y {
                        end.x - start.x
                    } else {
                        px(8.)
                    };
                    i.mouse_down(
                        &MouseDownEvent {
                            position: i.bounds.unwrap().origin
                                + point(start.x + width * across, start.y + i.line_height() / 2.),
                            modifiers: gpui::Modifiers {
                                shift,
                                ..Default::default()
                            },
                            click_count: 1,
                            ..Default::default()
                        },
                        w,
                        cx,
                    );
                    i.end_drag();
                    assert_eq!(i.selection, expected, "{at} {across}");
                })
                .unwrap();
        }
    }

    #[gpui::test]
    fn the_caret_after_a_row_that_fills_the_textarea_stays_inside_it(cx: &mut TestAppContext) {
        let window = field(cx, false);
        // Sweeping the font size sweeps how much of the width the last character leaves free.
        for tenths in 100..200 {
            window
                .update(cx, |i, _, _| i.font_size = tenths as f32 / 10.)
                .unwrap();
            replace(window, &"a".repeat(200), cx);
            let first_row_len = window
                .update(cx, |i, _, _| {
                    (1..200).find(|at| i.position(*at).y > px(0.)).unwrap() - 1
                })
                .unwrap();
            replace(window, &"a".repeat(first_row_len), cx);
            window
                .update(cx, |i, _, _| {
                    let caret = i.position(i.cursor());
                    assert_eq!(caret.y, px(0.), "font size {}", i.font_size);
                    assert!(
                        caret.x + CARET_WIDTH <= i.bounds.unwrap().size.width,
                        "font size {}: caret at {:?} in a {:?} wide textarea",
                        i.font_size,
                        caret.x,
                        i.bounds.unwrap().size.width
                    );
                })
                .unwrap();
        }
    }
    #[gpui::test]
    fn spaces_typed_after_a_row_filling_word_leave_the_word_on_its_row(cx: &mut TestAppContext) {
        let window = field(cx, false);
        replace(window, &"a".repeat(200), cx);
        let first_row_len = window
            .update(cx, |i, _, _| {
                (1..200).find(|at| i.position(*at).y > px(0.)).unwrap() - 1
            })
            .unwrap();
        let row = format!("{} {}", "a".repeat(10), "a".repeat(first_row_len - 11));
        let inside_second_word = 12;
        replace(window, &format!("{row}   "), cx);
        window
            .update(cx, |i, _, _| {
                let caret = i.position(i.cursor());
                assert_eq!(i.position(inside_second_word).y, px(0.));
                assert_eq!(caret.y, px(0.));
                assert!(caret.x + CARET_WIDTH <= i.bounds.unwrap().size.width);
            })
            .unwrap();
        replace(window, &format!("{row}   b"), cx);
        window
            .update(cx, |i, _, _| {
                assert_eq!(i.position(inside_second_word).y, px(0.));
                assert_eq!(i.position(i.cursor()).y, i.line_height());
            })
            .unwrap();
    }
    #[gpui::test]
    fn field_limits_and_disabled_editing_preserve_text(cx: &mut TestAppContext) {
        let window = field(cx, true);
        window
            .update(cx, |input, _, _| input.set_max_chars(48))
            .unwrap();
        replace(window, &format!("{}🙂🙂", "a".repeat(45)), cx);
        window
            .update(cx, |input, _, _| {
                assert_eq!(input.content.encode_utf16().count(), 47);
                input.set_read_only(true);
            })
            .unwrap();
        replace(window, "must not replace while signing in", cx);
        window
            .update(cx, |input, _, _| {
                assert_eq!(input.content.encode_utf16().count(), 47)
            })
            .unwrap();
    }
    #[gpui::test]
    fn shift_enter_and_option_enter_add_a_line(cx: &mut TestAppContext) {
        let window = field(cx, false);
        replace(window, "a", cx);
        cx.simulate_keystrokes(window.into(), "alt-enter b shift-enter c");
        window
            .update(cx, |input, _, _| assert_eq!(input.content, "a\nb\nc"))
            .unwrap();
        let window = field(cx, true);
        replace(window, "a", cx);
        cx.simulate_keystrokes(window.into(), "alt-enter shift-enter");
        window
            .update(cx, |input, _, _| assert_eq!(input.content, "a"))
            .unwrap();
    }
    fn replace(window: WindowHandle<Input>, text: &str, cx: &mut TestAppContext) {
        window
            .update(cx, |input, w, cx| {
                input.select_all(&SelectAll, w, cx);
                input.replace_text_in_range(None, text, w, cx);
            })
            .unwrap();
        cx.refresh().unwrap();
    }
    fn selected(input: &Entity<Input>, cx: &TestAppContext) -> String {
        input.read_with(cx, |i, _| i.content[i.selection.clone()].to_string())
    }

    #[gpui::test]
    fn inline_commands_preserve_text_geometry_wrapping_and_clipboard(cx: &mut TestAppContext) {
        let window = field(cx, false);
        let input = window.root(cx).unwrap();
        window
            .update(cx, |i, _, cx| i.enable_inline_commands(cx))
            .unwrap();
        for (name, icon) in [
            ("plan", "ai-idea"),
            ("operator", "cursor-magic"),
            ("orchestrator", "share"),
        ] {
            let text = format!(
                "/{name} café 🙂\nA long prompt that wraps across several visual lines and keeps the full input width."
            );
            replace(window, &text, cx);
            input.read_with(cx, |i, _| {
                let layout = i.command_layout().unwrap();
                assert_eq!(layout.mode.icon(), icon);
                assert!(i.position(1).x >= px(14.));
                assert_eq!(i.position(name.len() + 2).y, px(0.));
                assert!(i.has_message_text());
                for (at, _) in text.char_indices().skip(1) {
                    assert_eq!(i.index(i.position(at)), at, "{name}: offset {at}");
                }
                let next_line = text.find('\n').unwrap() + 1;
                assert_eq!(i.position(next_line).x, px(0.));
                assert!(!i.lines[1].wrap_boundaries().is_empty());
            });
            cx.simulate_keystrokes(
                window.into(),
                if cfg!(target_os = "macos") {
                    "cmd-a cmd-c"
                } else {
                    "ctrl-a ctrl-c"
                },
            );
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().as_deref(),
                Some(text.as_str())
            );
        }
        replace(window, "/plan ", cx);
        assert!(!input.read_with(cx, |i, _| i.has_message_text()));
        replace(window, "/ plan", cx);
        assert!(input.read_with(cx, |i, _| i.command_layout().is_none()
            && i.has_message_text()));
    }

    #[gpui::test]
    fn retained_inline_mode_keeps_placeholder_caret_and_ime_in_sync(cx: &mut TestAppContext) {
        let window = field(cx, false);
        let input = window.root(cx).unwrap();
        window
            .update(cx, |i, _, cx| {
                i.enable_inline_commands(cx);
                i.selected_command(Some(Command::Plan), cx);
            })
            .unwrap();
        cx.refresh().unwrap();
        input.read_with(cx, |i, _| {
            assert!(i.content.is_empty());
            assert!(i.position(0).x > px(14.));
            assert_eq!(i.index(i.position(0)), 0);
            assert!(!i.has_message_text());
        });
        window
            .update(cx, |i, w, cx| {
                i.replace_and_mark_text_in_range(None, "日本", Some(2..2), w, cx);
            })
            .unwrap();
        cx.refresh().unwrap();
        input.read_with(cx, |i, _| {
            assert!(i.is_composing());
            assert_eq!(i.index(i.position("日本".len())), "日本".len());
        });
        window
            .update(cx, |i, w, cx| {
                i.replace_text_in_range(None, "日本語", w, cx);
                assert_eq!(i.content.as_ref(), "日本語");
                assert_eq!(i.take(cx).as_deref(), Some("日本語"));
            })
            .unwrap();
    }

    #[gpui::test]
    fn keyboard_selection_dispatches_in_search_and_composer(cx: &mut TestAppContext) {
        let modifier = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        let word_modifier = if cfg!(target_os = "macos") {
            "alt"
        } else {
            "ctrl"
        };
        let start = if cfg!(target_os = "macos") {
            "cmd-left"
        } else {
            "home"
        };
        let end = if cfg!(target_os = "macos") {
            "cmd-right"
        } else {
            "end"
        };
        let select_start = if cfg!(target_os = "macos") {
            "cmd-shift-left"
        } else {
            "shift-home"
        };
        let select_end = if cfg!(target_os = "macos") {
            "cmd-shift-right"
        } else {
            "shift-end"
        };
        for single_line in [true, false] {
            let window = field(cx, single_line);
            let input = window.root(cx).unwrap();
            replace(window, "alpha café omega", cx);
            cx.simulate_keystrokes(window.into(), select_start);
            assert_eq!(selected(&input, cx), "alpha café omega");
            assert!(input.read_with(cx, |i, _| i.reversed));
            cx.simulate_keystrokes(
                window.into(),
                &format!("right {word_modifier}-shift-left {modifier}-c"),
            );
            assert_eq!(selected(&input, cx), "omega");
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().as_deref(),
                Some("omega")
            );
            cx.simulate_keystrokes(
                window.into(),
                &format!("{start} shift-right shift-left {select_end}"),
            );
            assert_eq!(selected(&input, cx), "alpha café omega");
            assert!(!input.read_with(cx, |i, _| i.reversed));
            cx.simulate_keystrokes(window.into(), &format!("{end} {word_modifier}-backspace"));
            assert_eq!(
                input.read_with(cx, |i, _| i.content.to_string()),
                "alpha café "
            );
            replace(window, "café e\u{301}🙂", cx);
            cx.simulate_keystrokes(window.into(), "shift-left shift-left");
            assert_eq!(selected(&input, cx), "e\u{301}🙂");
            cx.simulate_input(window.into(), "X");
            assert_eq!(input.read_with(cx, |i, _| i.content.to_string()), "café X");
        }
    }

    #[cfg(target_os = "macos")]
    #[gpui::test]
    fn control_keys_edit_as_a_macos_text_view_does(cx: &mut TestAppContext) {
        let window = field(cx, false);
        let input = window.root(cx).unwrap();
        // Each row is the result NSTextView gives for the same key from the same caret.
        for (caret, key, expected) in [
            (5, "ctrl-a", "|one two\nthree four"),
            (5, "ctrl-e", "one two|\nthree four"),
            (5, "ctrl-b", "one |two\nthree four"),
            (5, "ctrl-f", "one tw|o\nthree four"),
            (5, "ctrl-n", "one two\nthree| four"),
            (13, "ctrl-p", "one t|wo\nthree four"),
            (5, "ctrl-d", "one t|o\nthree four"),
            (5, "ctrl-h", "one |wo\nthree four"),
            (5, "ctrl-k", "one t|\nthree four"),
            (5, "ctrl-left", "|one two\nthree four"),
            (5, "ctrl-right", "one two|\nthree four"),
            (5, "ctrl-shift-a", "[one t]wo\nthree four"),
            (5, "ctrl-shift-e", "one t[wo]\nthree four"),
            (5, "ctrl-shift-b", "one [t]wo\nthree four"),
            (5, "ctrl-shift-f", "one t[w]o\nthree four"),
            (5, "ctrl-shift-n", "one t[wo\nthree] four"),
            (13, "ctrl-shift-p", "one t[wo\nthree] four"),
            (5, "ctrl-shift-left", "[one t]wo\nthree four"),
            (5, "ctrl-shift-right", "one t[wo]\nthree four"),
            (5, "ctrl-alt-b", "one |two\nthree four"),
            (5, "ctrl-alt-f", "one two|\nthree four"),
            (5, "ctrl-alt-shift-b", "one [t]wo\nthree four"),
            (5, "ctrl-alt-shift-f", "one t[wo]\nthree four"),
            (5, "ctrl-alt-backspace", "one |wo\nthree four"),
            (5, "alt-enter", "one t\n|wo\nthree four"),
        ] {
            replace(window, "one two\nthree four", cx);
            window
                .update(cx, |i, _, cx| i.select_range(caret..caret, cx))
                .unwrap();
            cx.refresh().unwrap();
            cx.simulate_keystrokes(window.into(), key);
            let marked = input.read_with(cx, |i, _| {
                let mut text = i.content.to_string();
                if i.selection.is_empty() {
                    text.insert(i.selection.start, '|');
                } else {
                    text.insert(i.selection.end, ']');
                    text.insert(i.selection.start, '[');
                }
                text
            });
            assert_eq!(marked, expected, "{key}");
        }
    }

    #[gpui::test]
    fn multiline_line_and_document_selection_preserve_the_anchor(cx: &mut TestAppContext) {
        let window = field(cx, false);
        let input = window.root(cx).unwrap();
        replace(window, "first line\nsecond word\nlast line", cx);
        let (start, end, select_start, select_end, doc_start, doc_end) =
            if cfg!(target_os = "macos") {
                (
                    "cmd-left",
                    "cmd-right",
                    "cmd-shift-left",
                    "cmd-shift-right",
                    "cmd-up",
                    "cmd-shift-down",
                )
            } else {
                (
                    "home",
                    "end",
                    "shift-home",
                    "shift-end",
                    "ctrl-home",
                    "ctrl-shift-end",
                )
            };
        cx.simulate_keystrokes(window.into(), &format!("{start} up {end} {select_start}"));
        assert_eq!(selected(&input, cx), "second word");
        cx.simulate_keystrokes(window.into(), &format!("left {select_end}"));
        assert_eq!(selected(&input, cx), "second word");
        cx.simulate_keystrokes(window.into(), "left shift-down");
        assert_eq!(selected(&input, cx), "second word\n");
        cx.simulate_keystrokes(window.into(), &format!("{doc_start} {doc_end}"));
        assert_eq!(selected(&input, cx), "first line\nsecond word\nlast line");
        replace(
            window,
            "A long composer line that wraps around the field width several times to check visual line selection.",
            cx,
        );
        assert!(input.read_with(cx, |i, _| !i.lines[0].wrap_boundaries().is_empty()));
        cx.simulate_keystrokes(window.into(), select_start);
        let last_visual_line = selected(&input, cx);
        assert!(
            last_visual_line.ends_with("selection.")
                && last_visual_line.len() < input.read_with(cx, |i, _| i.content.len())
        );
    }

    #[gpui::test]
    fn search_repaints_keep_placeholder_still_and_long_queries_scroll_horizontally(
        cx: &mut TestAppContext,
    ) {
        let window = field(cx, true);
        let input = window.root(cx).unwrap();
        let bounds = input.read_with(cx, |i, _| i.bounds.unwrap());
        for _ in 0..12 {
            cx.refresh().unwrap();
            input.read_with(cx, |i, _| {
                assert_eq!(
                    i.scroll_y,
                    px(0.),
                    "placeholder must stay on the same baseline"
                );
                assert_eq!(i.bounds.unwrap(), bounds);
            });
        }
        replace(window, &"a long search query 🙂 ".repeat(20), cx);
        input.read_with(cx, |i, _| {
            assert_eq!(i.scroll_y, px(0.));
            assert!(i.scroll_x > px(0.));
            assert_eq!(i.lines.len(), 1);
            assert!(i.lines[0].wrap_boundaries().is_empty());
            let caret = i.position(i.cursor()).x - i.scroll_x;
            assert!(caret >= px(0.) && caret < bounds.size.width);
            let click = bounds.origin + point(px(30.), px(10.));
            let at = i.mouse_index(click);
            assert!(at > 0 && i.content.is_char_boundary(at));
        });
        cx.simulate_keystrokes(
            window.into(),
            if cfg!(target_os = "macos") {
                "cmd-left"
            } else {
                "home"
            },
        );
        cx.refresh().unwrap();
        assert_eq!(input.read_with(cx, |i, _| i.scroll_x), px(0.));
        replace(window, "first\nsecond\r\nthird", cx);
        assert_eq!(
            input.read_with(cx, |i, _| i.content.to_string()),
            "first second third"
        );
        replace(window, "", cx);
        for _ in 0..6 {
            cx.refresh().unwrap();
            assert_eq!(
                input.read_with(cx, |i, _| (i.scroll_x, i.scroll_y)),
                (px(0.), px(0.))
            );
        }
    }
    #[gpui::test]
    fn secret_fields_preserve_unicode_value_and_mask_drawing_ime_and_clipboard(
        cx: &mut TestAppContext,
    ) {
        let window = field(cx, true);
        let secret = "päss🙂e\u{301}";
        replace(window, secret, cx);
        window
            .update(cx, |input, window, cx| {
                input.set_secret(true);
                input.select_all(&SelectAll, window, cx);
                assert_eq!(input.content.as_ref(), secret);
                let (display, _) = input.display_text();
                assert!(!display.is_empty());
                assert!(display.chars().all(|ch| ch == '*'));
                let units = secret.encode_utf16().count();
                let mut actual = None;
                assert_eq!(
                    input.text_for_range(0..units, &mut actual, window, cx),
                    Some("*".repeat(units))
                );
                assert_eq!(actual, Some(0..units));
                cx.write_to_clipboard(ClipboardItem::new_string("existing clipboard".into()));
                input.copy(&Copy, window, cx);
                assert_eq!(
                    cx.read_from_clipboard().unwrap().text().as_deref(),
                    Some("existing clipboard")
                );
                input.set_secret(false);
                assert_eq!(input.display_text().0.as_ref(), secret);
                input.copy(&Copy, window, cx);
                assert_eq!(
                    cx.read_from_clipboard().unwrap().text().as_deref(),
                    Some(secret)
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn backspacing_overflowed_newlines_scrolls_the_draft_back_into_view(cx: &mut TestAppContext) {
        let window = field(cx, false);
        let input = window.root(cx).unwrap();
        replace(window, "one\ntwo\nthree", cx);
        for _ in 0..10 {
            cx.simulate_keystrokes(window.into(), "shift-enter");
        }
        assert!(input.read_with(cx, |i, _| i.scroll_y) > px(0.));
        for _ in 0..10 {
            cx.simulate_keystrokes(window.into(), "backspace");
        }
        assert_eq!(
            input.read_with(cx, |i, _| i.content.to_string()),
            "one\ntwo\nthree"
        );
        assert_eq!(input.read_with(cx, |i, _| i.scroll_y), px(0.));
    }
    #[gpui::test]
    fn ime_replacement_and_grapheme_deletion(cx: &mut TestAppContext) {
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| cx.new(Input::new))
                .unwrap()
        });
        window
            .update(cx, |input, w, cx| {
                input.replace_text_in_range(None, "a🙂", w, cx);
                input.replace_and_mark_text_in_range(None, "に", Some(1..1), w, cx);
                assert!(input.is_composing());
                assert_eq!(input.content.as_ref(), "a🙂に");
                assert!(
                    input.take(cx).is_none(),
                    "Enter during composition must not submit"
                );
                input.replace_and_mark_text_in_range(None, "日本", Some(2..2), w, cx);
                assert_eq!(input.content.as_ref(), "a🙂日本");
                assert_eq!(input.selected_text_range(false, w, cx).unwrap().range, 5..5);
                input.replace_text_in_range(None, "日本語", w, cx);
                assert!(!input.is_composing());
                assert_eq!(input.content.as_ref(), "a🙂日本語");
                input.select_all(&SelectAll, w, cx);
                input.replace_text_in_range(None, "e\u{301}🙂", w, cx);
                input.backspace(&Backspace, w, cx);
                assert_eq!(input.content.as_ref(), "e\u{301}");
                input.backspace(&Backspace, w, cx);
                assert!(input.content.is_empty());
                input.replace_text_in_range(None, "line one\nline two", w, cx);
                assert_eq!(input.take(cx).as_deref(), Some("line one\nline two"));
            })
            .unwrap();
    }

    #[gpui::test]
    fn image_markers_edit_as_whole_pills_and_follow_their_images(cx: &mut TestAppContext) {
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| cx.new(Input::new))
                .unwrap()
        });
        window
            .update(cx, |input, w, cx| {
                // Pasting two images into an empty draft, then typing between.
                input.set_image_count(1, cx);
                input.insert_image_markers(&[1], cx);
                assert_eq!(input.content.as_ref(), "[Image #1] ");
                input.replace_text_in_range(None, "vs", w, cx);
                input.set_image_count(2, cx);
                input.insert_image_markers(&[2], cx);
                assert_eq!(input.content.as_ref(), "[Image #1] vs [Image #2] ");
                let end = input.content.len();
                assert_eq!(input.selection, end..end);
                // The caret steps over a pill in one move, both ways.
                input.left(&Left, w, cx);
                assert_eq!(input.cursor(), end - 1);
                input.left(&Left, w, cx);
                assert_eq!(input.cursor(), 14);
                input.right(&Right, w, cx);
                assert_eq!(input.cursor(), 24);
                // Clicks and word moves never leave the caret inside one.
                input.move_to(17, cx);
                assert_eq!(input.cursor(), 14);
                input.move_to(22, cx);
                assert_eq!(input.cursor(), 24);
                input.move_to(14, cx);
                input.select_to(16, cx);
                assert_eq!(input.selection, 14..24);
                // Backspace after a pill removes the whole marker.
                input.move_to(24, cx);
                input.backspace(&Backspace, w, cx);
                assert_eq!(input.content.as_ref(), "[Image #1] vs  ");
                // An `[Image #N]` naming no attached image is plain text.
                input.set_text("[Image #1] [Image #3]".into(), cx);
                let end = input.content.len();
                input.left(&Left, w, cx);
                assert_eq!(input.cursor(), end - 1);
                // Removing image 1 of 2 drops its marker; #2 becomes #1.
                input.set_text("[Image #1] then [Image #2] ok".into(), cx);
                input.move_to(input.content.len(), cx);
                input.remove_image_markers(1, 2, cx);
                assert_eq!(input.content.as_ref(), "then [Image #1] ok");
                assert_eq!(input.cursor(), input.content.len());
            })
            .unwrap();
    }

    #[gpui::test]
    fn title_field_wraps_caps_height_submits_on_enter_and_strips_line_breaks(
        cx: &mut TestAppContext,
    ) {
        let window = cx.update(|cx| {
            bind(cx);
            crate::popover::bind(cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(260.), px(300.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|cx| {
                        Input::title_field(
                            "Task title",
                            "Task title",
                            crate::theme::content(0.35),
                            cx,
                        )
                    })
                },
            )
            .unwrap()
        });
        let input = window.root(cx).unwrap();
        let submitted = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        cx.update({
            let submitted = submitted.clone();
            |cx| {
                cx.subscribe(&input, move |_, _: &Submitted, _| {
                    submitted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                })
                .detach();
            }
        });
        window
            .update(cx, |input, w, cx| w.focus(&input.focus, cx))
            .unwrap();
        cx.refresh().unwrap();

        replace(window, "Short title", cx);
        input.read_with(cx, |i, _| {
            assert_eq!(i.bounds.unwrap().size.height, px(24.));
            assert_eq!(i.lines.len(), 1);
            assert!(i.lines[0].wrap_boundaries().is_empty());
        });

        // Enter submits; Shift+Enter and Alt+Enter leave the text unchanged.
        cx.simulate_keystrokes(window.into(), "enter");
        assert_eq!(submitted.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(
            input.read_with(cx, |i, _| i.content.to_string()),
            "Short title"
        );

        cx.simulate_keystrokes(window.into(), "shift-enter alt-enter");
        assert_eq!(submitted.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(
            input.read_with(cx, |i, _| i.content.to_string()),
            "Short title"
        );

        // Line breaks in replaced, pasted or IME text become spaces.
        replace(window, "first\nsecond\r\nthird", cx);
        assert_eq!(
            input.read_with(cx, |i, _| i.content.to_string()),
            "first second third"
        );
        window
            .update(cx, |i, w, cx| {
                i.select_all(&SelectAll, w, cx);
                cx.write_to_clipboard(ClipboardItem::new_string("alpha\r\nbeta\ngamma".into()));
                i.paste(&Paste, w, cx);
            })
            .unwrap();
        cx.refresh().unwrap();
        assert_eq!(
            input.read_with(cx, |i, _| i.content.to_string()),
            "alpha beta gamma"
        );
        window
            .update(cx, |i, w, cx| {
                i.select_all(&SelectAll, w, cx);
                i.replace_and_mark_text_in_range(None, "ime\ntext", None, w, cx);
            })
            .unwrap();
        cx.refresh().unwrap();
        assert_eq!(
            input.read_with(cx, |i, _| i.content.to_string()),
            "ime text"
        );

        // Long text wraps within one paragraph, caps at max_height, and opens at the top.
        let long =
            "A long task title that wraps across many visual lines inside the dialog. ".repeat(8);
        replace(window, &long, cx);
        input.read_with(cx, |i, _| {
            assert_eq!(i.lines.len(), 1);
            assert!(!i.lines[0].wrap_boundaries().is_empty());
            assert_eq!(i.bounds.unwrap().size.height, px(i.max_height));
            assert_eq!(i.scroll_x, px(0.));
            assert!(i.scroll_y > px(0.));
        });
        window
            .update(cx, |i, _, cx| i.select_range(0..0, cx))
            .unwrap();
        cx.refresh().unwrap();
        input.read_with(cx, |i, _| {
            assert_eq!(i.selection, 0..0);
            assert_eq!(i.scroll_x, px(0.));
            assert_eq!(i.scroll_y, px(0.));
        });
    }

    #[gpui::test]
    fn signature_help_keeps_off_the_quick_composers_system_wide_key(cx: &mut TestAppContext) {
        cx.update(|cx| {
            bind(cx);
            let keymap = cx.key_bindings();
            let keymap = keymap.borrow();
            let keys: Vec<String> = keymap
                .bindings_for_action(&ShowSignature)
                .filter_map(|binding| Some(binding.keystrokes().first()?.unparse()))
                .collect();
            assert_eq!(keys, ["ctrl-shift-space"]);
        });
    }
}
