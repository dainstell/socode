//! The editor shares native selection/IME handling with Input and retains glyph
//! runs for visible lines. Scroll position is independent of the caret.
use super::*;
use crate::code_editor::{CompletionItem, Decor, Severity, popup_place::Area};
use crate::{
    editor_analysis::Analysis,
    editor_scrollbar::{Metrics, WIDTH},
};
use gpui::{AnyElement, Task};
use std::{cell::Cell, rc::Rc, sync::Arc};

#[path = "../code_editor/editor.rs"]
mod ext;
#[cfg(test)]
#[path = "../code_editor/editor_tests.rs"]
mod ext_tests;
#[path = "../code_editor/editor_gutter.rs"]
mod gutter;
#[path = "../code_editor/editor_indent.rs"]
mod indenting;
#[path = "../code_editor/editor_lines.rs"]
mod lines;
#[path = "../code_editor/editor_motion.rs"]
mod moving;
#[path = "../code_editor/editor_popups.rs"]
mod popups;
#[path = "../code_editor/editor_reading.rs"]
mod reading;
#[path = "../code_editor/editor_refactor.rs"]
mod refactor_ui;
pub(crate) use refactor_ui::EditorNotice;

const TOP_PADDING: f32 = 8.;
const BOTTOM_PADDING: f32 = 32.;

#[derive(Clone)]
struct MarkerHit {
    bounds: Bounds<Pixels>,
    pos: usize,
    diagnostic: bool,
    message: SharedString,
}

pub(crate) type Completer = std::sync::Arc<
    dyn Fn(&str, usize, bool) -> Vec<crate::editor_analysis::Completion> + Send + Sync,
>;

pub(super) struct Code {
    hovered_change: Option<usize>,
    can_stage: bool,
    suppress_completion: bool,
    diff: bool,
    deleted_rows: Vec<(f32, f32, String, usize, Vec<crate::editor_analysis::Token>)>,
    path: String,
    completions: Vec<CompletionItem>,
    completion_index: usize,
    /// The selection was moved by hand, so it is the user's choice.
    completion_stepped: bool,
    completion_task: Option<Task<()>>,
    completion_source: Option<(SharedString, usize)>,
    /// Replaces the QuickJS completion (SQL consoles know their catalog).
    completer: Option<Completer>,
    folded: Vec<crate::editor_analysis::Fold>,
    search_matches: Vec<Range<usize>>,
    offsets: Vec<usize>,
    visible: Vec<(usize, WrappedLine)>,
    reveal: bool,
    /// Pending diff change to place in view with context on the next prepaint.
    reveal_change: Option<usize>,
    /// Measured vertical span of each diff change in `analysis.changes`.
    change_spans: Vec<ChangeSpan>,
    max_width: Pixels,
    wrap: bool,
    layout_width: Option<Pixels>,
    tops: Vec<f32>,
    analysis: Arc<Analysis>,
    /// The buffer as of the last change, which `analysis` offsets follow.
    text: SharedString,
    rail: Option<Bounds<Pixels>>,
    drag_offset: Option<f32>,
    hovered: bool,
    markers: Vec<MarkerHit>,
    hovered_marker: Option<usize>,
    affinity: Cell<Option<(usize, bool)>>,
    /// What outside code draws on this editor. `None` until something is set,
    /// so an editor nobody extends pays nothing for it.
    decor: Option<Rc<Decor>>,
    /// Providers and the state of their popovers, likewise absent by default.
    ext: Option<Box<ext::Ext>>,
    /// The carets besides the primary `Input::selection`, in no order.
    carets: Vec<Caret>,
    /// Set by an edit made for every caret, so the change keeps them.
    keep_carets: bool,
    /// Shift+arrows and dragging select a rectangle.
    column_mode: bool,
    /// The rectangle being selected in column mode.
    block: Option<Block>,
    /// Width of one character of the editor font, as last measured.
    char_width: f32,
    /// The word Select Next Occurrence started from at a bare caret; while
    /// it is what is selected, only whole words match.
    occurrence_word: Option<String>,
    /// What Extend Selection grew from, for Shrink Selection.
    expansion: Option<lines::Expansion>,
    /// A parse for Extend Selection, made the first time it is used.
    structure: Option<Box<crate::editor_syntax::Structure>>,
    /// How the file indents, worked out the first time it is needed.
    indent: Option<crate::code_editor::indent::Style>,
    /// The columns carets moving up and down are heading for.
    goals: std::cell::RefCell<moving::Goals>,
    /// A vertical move asks the view to keep lines around the caret.
    margin: Cell<bool>,
    /// The file's classes and functions, for the sticky lines.
    outline: Arc<Vec<crate::code_editor::symbols::Symbol>>,
    /// Where the sticky lines were drawn, and where a press on each goes.
    sticky: Vec<(Bounds<Pixels>, usize)>,
    sticky_hovered: bool,
}
/// Measured vertical bounds of one diff change in document coordinates.
#[derive(Clone, Copy, Debug)]
struct ChangeSpan {
    /// Top of the change, including any deleted rows drawn above its first line.
    top: f32,
    /// Bottom of its deleted rows and first changed line (or caret line for pure deletions).
    first_bottom: f32,
    /// Bottom of the whole change.
    bottom: f32,
}
/// A caret other than the primary one, with the text it selects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Caret {
    pub(super) range: Range<usize>,
    pub(super) reversed: bool,
}
impl Caret {
    pub(super) fn at(at: usize) -> Self {
        Self {
            range: at..at,
            reversed: false,
        }
    }
    /// Where the caret itself is, at one end of its selection.
    pub(super) fn head(&self) -> usize {
        if self.reversed {
            self.range.start
        } else {
            self.range.end
        }
    }
}
/// A column selection's corners as (row, column) pairs, columns counted in
/// characters and allowed past a line's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Block {
    pub(super) anchor: (usize, usize),
    pub(super) head: (usize, usize),
}
impl Code {
    /// The file this editor shows, as it was opened.
    pub(super) fn path(&self) -> &str {
        &self.path
    }
    /// Replaces the list. An item the user stepped to stays selected when
    /// the new list has it; otherwise the best match is.
    fn show_completions(&mut self, items: Vec<CompletionItem>) {
        let chosen = (self.completion_stepped)
            .then(|| self.completions.get(self.completion_index))
            .flatten()
            .and_then(|chosen| items.iter().position(|item| item.label == chosen.label));
        self.completions = items;
        self.completion_stepped = chosen.is_some();
        self.completion_index = chosen.unwrap_or(0);
    }
    /// The caret is in a comment or a string, where the file's names are
    /// not what is being written.
    fn in_prose(&self, at: usize) -> bool {
        let Some(before) = at.checked_sub(1) else {
            return false;
        };
        self.analysis.tokens.iter().any(|token| {
            token.from <= before
                && before < token.to
                && (token.kind.contains("comment") || token.kind.contains("string"))
        })
    }
    fn new() -> Self {
        Self {
            hovered_change: None,
            can_stage: false,
            suppress_completion: false,
            diff: false,
            deleted_rows: Vec::new(),
            path: String::new(),
            completions: Vec::new(),
            completion_index: 0,
            completion_stepped: false,
            completion_task: None,
            completion_source: None,
            completer: None,
            folded: Vec::new(),
            search_matches: Vec::new(),
            offsets: vec![0],
            visible: Vec::new(),
            reveal: true,
            reveal_change: None,
            change_spans: Vec::new(),
            max_width: px(0.),
            wrap: true,
            layout_width: None,
            tops: vec![TOP_PADDING, TOP_PADDING + 20.],
            analysis: Arc::new(Analysis::default()),
            text: SharedString::default(),
            rail: None,
            drag_offset: None,
            hovered: false,
            markers: Vec::new(),
            hovered_marker: None,
            affinity: Cell::new(None),
            decor: None,
            ext: None,
            carets: Vec::new(),
            keep_carets: false,
            column_mode: false,
            block: None,
            char_width: 7.5,
            occurrence_word: None,
            expansion: None,
            structure: None,
            indent: None,
            goals: Default::default(),
            margin: Cell::new(false),
            outline: Arc::default(),
            sticky: Vec::new(),
            sticky_hovered: false,
        }
    }
    pub(super) fn clear_reveal(&mut self) {
        self.reveal = false;
        self.reveal_change = None;
    }
    fn row(&self, offset: usize) -> usize {
        self.offsets
            .partition_point(|start| *start <= offset)
            .saturating_sub(1)
    }
    fn fold_at(&self, row: usize) -> Option<&crate::editor_analysis::Fold> {
        self.folded.iter().find(|f| self.row(f.from) == row)
    }
    fn hidden(&self, row: usize) -> bool {
        self.folded
            .iter()
            .any(|f| row > self.row(f.from) && row <= self.row(f.to))
    }
    fn display_row(&self, at: usize) -> usize {
        let row = self.row(at);
        self.folded
            .iter()
            .find(|f| row > self.row(f.from) && row <= self.row(f.to))
            .map_or(row, |f| self.row(f.from))
    }
    fn display_offset(&self, row: usize, at: usize) -> usize {
        let start = self.offsets[row];
        if let Some(f) = self.fold_at(row) {
            if at >= f.to {
                return f.from - start + "…".len() + at - f.to;
            }
            if at > f.from {
                return f.from - start;
            }
        }
        at.saturating_sub(start)
    }
    fn source_offset(&self, row: usize, at: usize) -> usize {
        let start = self.offsets[row];
        if let Some(f) = self.fold_at(row) {
            let prefix = f.from - start;
            if at > prefix {
                return f.to + at.saturating_sub(prefix + "…".len());
            }
        }
        start + at
    }
    fn source_end(&self, row: usize, len: usize) -> usize {
        let row = self.fold_at(row).map_or(row, |f| self.row(f.to));
        self.offsets.get(row + 1).map_or(len, |s| s - 1)
    }
    fn gutter(&self) -> f32 {
        let digits = self.offsets.len().to_string().len() as f32;
        let slots = self.decor.as_ref().map_or(0., |decor| decor.width());
        slots
            + if self.diff {
                4. + 12. + digits * 7.5 + 5. + 16. + 1. + 6.
            } else {
                4. + (digits * 7.5 + 12.).max(36.) + 12. + 1. + 6.
            }
    }
    /// Where the editor's own diagnostics and the outside ones are.
    fn diagnostic_ranges(&self) -> impl Iterator<Item = (Range<usize>, Severity)> + '_ {
        self.analysis
            .diagnostics
            .iter()
            .map(|d| (d.range(), Severity::parse(&d.severity)))
            .chain(
                self.decor
                    .iter()
                    .flat_map(|decor| &decor.diagnostics)
                    .map(|d| (d.range.clone(), d.severity)),
            )
    }
    fn top(&self, row: usize, line_height: f32) -> f32 {
        self.tops
            .get(row)
            .copied()
            .unwrap_or(TOP_PADDING + row as f32 * line_height)
    }
    fn total(&self) -> f32 {
        self.tops.last().copied().unwrap_or(TOP_PADDING) + BOTTOM_PADDING
    }
    fn row_at_y(&self, y: f32) -> usize {
        self.tops
            .partition_point(|top| *top <= y)
            .saturating_sub(1)
            .min(self.offsets.len() - 1)
    }
}
impl Input {
    pub(crate) fn editor(cx: &mut Context<Self>) -> Self {
        let mut input = Self::new(cx);
        input.code = Some(Code::new());
        input.code.as_mut().unwrap().wrap = cx
            .try_global::<crate::settings::Preferences>()
            .is_none_or(|p| p.file_word_wrap);
        input.label = "File editor".into();
        input.placeholder = "".into();
        input.font_size = 12.5;
        input.line_height = 20.;
        input.secondary_submit = true;
        input
    }
    pub(crate) fn set_editor_diff(&mut self, diff: bool, can_stage: bool) {
        if let Some(code) = &mut self.code {
            code.can_stage = can_stage;
        }
        if let Some(code) = &mut self.code
            && code.diff != diff
        {
            code.diff = diff;
            code.layout_width = None;
        }
    }
    #[cfg(any(test, feature = "selftest"))]
    pub(crate) fn completion_labels(&self) -> Vec<String> {
        self.code
            .as_ref()
            .map(|c| c.completions.iter().map(|o| o.label.clone()).collect())
            .unwrap_or_default()
    }
    pub(crate) fn set_editor_completer(&mut self, completer: Completer) {
        if let Some(code) = &mut self.code {
            code.completer = Some(completer);
        }
    }
    pub(crate) fn set_editor_path(&mut self, path: String) {
        if let Some(code) = &mut self.code {
            code.path = path;
            code.indent = None;
        }
    }
    pub(crate) fn selection_range(&self) -> Range<usize> {
        self.selection.clone()
    }
    pub(crate) fn replace_bytes(
        &mut self,
        range: Range<usize>,
        text: &str,
        cursor: usize,
        cx: &mut Context<Self>,
    ) {
        if self.read_only || self.is_composing() || !self.accept_code_edit(&range, text, cx) {
            return;
        }
        let caret = range.start + cursor.min(text.len());
        self.record_undo(EditKind::Other, &range, caret, cx);
        self.map_code_folds(&range, text.len());
        self.content = format!(
            "{}{}{}",
            &self.content[..range.start],
            text,
            &self.content[range.end..]
        )
        .into();
        let at = range.start + cursor.min(text.len());
        self.selection = at..at;
        self.reversed = false;
        self.code_changed();
        if let Some(code) = &mut self.code {
            code.suppress_completion = true;
        }
        cx.emit(Changed);
        cx.notify();
    }
    pub(super) fn unfold_range(&mut self, range: &Range<usize>) {
        if let Some(code) = &mut self.code {
            let before = code.folded.len();
            code.folded.retain(|f| {
                !(range.start > f.from && range.start < f.to
                    || range.end > f.from && range.end < f.to)
            });
            if code.folded.len() != before {
                code.layout_width = None;
            }
        }
    }
    pub(crate) fn set_search_matches(
        &mut self,
        matches: Vec<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        if let Some(code) = &mut self.code {
            code.search_matches = matches;
        }
        cx.notify();
    }
    pub(crate) fn schedule_completion(&mut self, explicit: bool, cx: &mut Context<Self>) {
        // With several carets the popup follows the primary one.
        if self.is_composing() || !self.selection.is_empty() {
            return;
        }
        let at = self.cursor();
        let typed = self.content[..at].chars().next_back();
        let asked = self.completion_request(typed, explicit);
        if !explicit
            && asked.is_none()
            && !typed.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')
        {
            return;
        }
        let Some(code) = &mut self.code else {
            return;
        };
        if !explicit && std::mem::take(&mut code.suppress_completion) {
            return;
        }
        let source = self.content.clone();
        let path = code.path.clone();
        let completer = code.completer.clone();
        let own = completer.is_some();
        // What the file itself offers is there at once. A completer of the
        // editor's own (a SQL console's) knows better than the words around.
        let local = match completer.is_none() && !code.in_prose(at) {
            true => crate::code_editor::local_completion::local(&path, &source, at),
            false => Default::default(),
        };
        // So is what the provider said about an earlier stretch of this
        // word; it is asked again only when that was not everything.
        let (cached, whole) = code.cached_completions(&source, at);
        let asked = asked.filter(|_| explicit || !whole);
        let here = match local.member {
            // Guesses about an object's members wait for the provider.
            true => Vec::new(),
            false => local.items.clone(),
        };
        let provided = !cached.is_empty();
        let shown = crate::code_editor::rank(
            crate::code_editor::merge_completions(here, cached),
            &source,
            at,
        );
        code.completion_source = Some((source.clone(), at));
        code.show_completions(shown);
        self.completion_selected(cx);
        cx.notify();
        let Some(code) = &mut self.code else {
            return;
        };
        // The editor's own completer is asked on every letter: where the
        // caret is decides what it offers. Its last list, narrowed, is up
        // meanwhile.
        if asked.is_none() && provided && !own {
            code.completion_task = None;
            return;
        }
        code.completion_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(if explicit || own {
                    0
                } else {
                    100
                }))
                .await;
            // An installed provider answers first; the built-in completers
            // still serve when it has nothing (no server for this file).
            let answer = match asked {
                Some(asked) => Some(asked.run(&source, at, cx).await),
                None => None,
            };
            let mut items = answer
                .as_ref()
                .map(|answer| answer.items.clone())
                .unwrap_or_default();
            if items.is_empty() {
                let text = source.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        match completer {
                            Some(complete) => Ok(complete(&text, at, explicit)),
                            None => crate::editor_analysis::complete(&path, &text, at, explicit),
                        }
                    })
                    .await;
                items = result
                    .unwrap_or_default()
                    .into_iter()
                    .map(CompletionItem::from)
                    .collect();
            }
            let _ = this.update(cx, |this, cx| {
                if this.content == source
                    && this.cursor() == at
                    && !this.is_composing()
                    && let Some(code) = &mut this.code
                    && code.completion_source.as_ref() == Some(&(source.clone(), at))
                {
                    if let Some(answer) = &answer {
                        code.cache_completions(&source, at, answer);
                    } else if own {
                        let answer = crate::code_editor::Completions {
                            items: items.clone(),
                            incomplete: true,
                        };
                        code.cache_completions(&source, at, &answer);
                    }
                    // Nobody knew the object's members: the file's guesses.
                    let here = match local.member && !items.is_empty() {
                        true => Vec::new(),
                        false => local.items,
                    };
                    let shown = crate::code_editor::rank(
                        crate::code_editor::merge_completions(here, items),
                        &source,
                        at,
                    );
                    code.show_completions(shown);
                    this.completion_selected(cx);
                    cx.notify();
                }
            });
        }));
    }
    pub(super) fn clear_completion(&mut self) {
        if let Some(code) = &mut self.code {
            code.completions.clear();
            code.completion_task = None;
            code.completion_source = None;
        }
    }
    pub(super) fn start_completion(
        &mut self,
        _: &Complete,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.schedule_completion(true, cx);
    }
    /// Takes the selected item, replacing the rest of the word at the caret.
    pub(super) fn accept_completion(&mut self, cx: &mut Context<Self>) -> bool {
        self.take_completion(false, cx).is_some()
    }
    /// Takes the selected item for a key: Tab replaces the word the caret
    /// is in, Enter inserts in front of what follows. Enter on a word that
    /// is typed in full already, with the list's first item untouched, is
    /// an Enter: the list closes and the key does its own work.
    pub(super) fn accept_completion_key(
        &mut self,
        enter: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.take_completion(enter, cx) {
            Some(called) => {
                if called {
                    self.request_signature(window, cx);
                }
                true
            }
            None => false,
        }
    }
    /// `None` when nothing was taken, else whether a call was written
    /// whose arguments come next.
    fn take_completion(&mut self, enter: bool, cx: &mut Context<Self>) -> Option<bool> {
        let code = self.code.as_ref()?;
        let at = self.cursor();
        if self.is_composing()
            || code.completion_source.as_ref() != Some(&(self.content.clone(), at))
        {
            return None;
        }
        let mut option = code.completions.get(code.completion_index).cloned()?;
        let path = code.path.clone();
        if enter
            && !code.completion_stepped
            && option.additional_edits.is_empty()
            && self.content.get(option.replace.start..at) == Some(option.insert.as_str())
        {
            self.clear_completion();
            cx.notify();
            return None;
        }
        if !enter && option.replace.end == at {
            option.replace.end += self.content[at..]
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .map(char::len_utf8)
                .sum::<usize>();
        }
        let called = crate::code_editor::call_parentheses(&mut option, &self.content, &path);
        self.apply_completion(option, cx);
        Some(called)
    }
    pub(super) fn completion_step(&mut self, backwards: bool, cx: &mut Context<Self>) -> bool {
        let Some(code) = &mut self.code else {
            return false;
        };
        if code.completions.is_empty() {
            return false;
        }
        code.completion_stepped = true;
        code.completion_index = (code.completion_index
            + code.completions.len()
            + if backwards {
                code.completions.len() - 1
            } else {
                1
            })
            % code.completions.len();
        self.completion_selected(cx);
        cx.notify();
        true
    }
    pub(super) fn dismiss_completion(
        &mut self,
        _: &DismissCompletion,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dismiss_popovers(cx) {
            return;
        }
        let Some(code) = &mut self.code else {
            cx.propagate();
            return;
        };
        if code.completions.is_empty() && code.completion_task.is_none() {
            // Escape leaves one caret, then goes to whoever is outside.
            if self.collapse_carets() {
                cx.notify();
            } else {
                cx.propagate();
            }
            return;
        }
        code.completions.clear();
        code.completion_task = None;
        code.completion_source = None;
        cx.notify();
    }
    fn expand_emmet(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(code) = &self.code else {
            return false;
        };
        let path = code.path.clone();
        // Expansion is requested explicitly with Tab. The same bounded worker
        // service is used here, and stale results never replace newer typing.
        let source = self.content.clone();
        let at = self.cursor();
        if !matches!(
            std::path::Path::new(&path)
                .extension()
                .and_then(|s| s.to_str()),
            Some("html" | "htm" | "jsx" | "tsx" | "md" | "mdx" | "markdown")
        ) {
            return false;
        }
        let token = source[..at].split_whitespace().last().unwrap_or("");
        if token.is_empty() || token.contains(['<', '=', ';', '"', '\'']) {
            return false;
        }
        cx.spawn(async move |this, cx| {
            let text = source.clone();
            let result = cx
                .background_executor()
                .spawn(async move { crate::editor_analysis::emmet(&path, &text, at) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.content == source && this.cursor() == at && !this.is_composing() {
                    if let Ok(Some(result)) = result {
                        this.replace_bytes(0..source.len(), &result.formatted, result.cursor, cx);
                    } else {
                        let tab = this.tab_text(at);
                        this.replace_bytes(at..at, &tab, tab.len(), cx);
                    }
                }
            });
        })
        .detach();
        true
    }
    pub(super) fn completion_popup(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let code = self.code.as_ref()?;
        if code.completions.is_empty()
            || code.completion_source.as_ref() != Some(&(self.content.clone(), self.cursor()))
        {
            return None;
        }
        let p = self.code_position(self.cursor());
        let gutter = code.gutter();
        // Rows, the list's own padding and its border.
        let height = code.completions.len().min(10) as f32 * 22. + 10.;
        let viewport = self.bounds.map_or(400., |b| b.size.height.as_f32());
        let y = (p.y - self.scroll_y).as_f32();
        let top = if y + self.line_height + height > viewport {
            (y - height).max(0.)
        } else {
            y + self.line_height
        };
        let first = code.completion_index.saturating_sub(9);
        let viewport_width = self.bounds.map_or(400., |b| b.size.width.as_f32() + gutter);
        let width = code
            .completions
            .iter()
            .map(|o| (o.label.chars().count() + o.detail.chars().count()) as f32 * 7.2 + 44.)
            .fold(180., f32::max)
            .min(400.)
            .min((viewport_width - 8.).max(1.));
        let left = (gutter + (p.x - self.scroll_x).as_f32())
            .clamp(4., (viewport_width - width - 4.).max(4.));
        let container = (viewport_width, viewport);
        let documentation = self.completion_documentation(
            container,
            Area::new(left, top, width, height),
            Area::new(0., y, viewport_width, self.line_height),
        );
        let list = div()
            .id("editor-completions")
            .debug_selector(|| "editor-completions".into())
            .role(Role::List)
            .aria_label("Autocomplete")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .rounded(px(6.))
            .border_1()
            .border_color(crate::theme::content(0.12))
            .bg(crate::theme::shell_fill().opacity(1.))
            .shadow_md()
            .overflow_hidden()
            .py_1()
            .children(
                code.completions
                    .iter()
                    .enumerate()
                    .skip(first)
                    .take(10)
                    .map(|(n, option)| {
                        div()
                            .id(("completion", n))
                            .role(Role::ListItem)
                            .aria_label(option.label.clone())
                            .px_2()
                            .h(px(22.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(12.))
                            .text_color(crate::theme::content(1.))
                            .when(n == code.completion_index, |d| {
                                d.bg(crate::theme::accent_color().opacity(0.25))
                            })
                            .child(div().text_color(crate::theme::content(0.5)).child(
                                match option.kind.as_str() {
                                    "function" | "method" => "ƒ",
                                    "keyword" => "k",
                                    "variable" | "field" | "property" => "v",
                                    "class" | "struct" | "interface" | "enum" => "C",
                                    "module" => "M",
                                    "constant" => "π",
                                    "table" => "T",
                                    "column" => "c",
                                    "schema" => "S",
                                    _ => "·",
                                },
                            ))
                            .child(option.label.clone())
                            .child(div().flex_1())
                            .child(
                                div()
                                    .text_color(crate::theme::content(0.5))
                                    .child(option.detail.clone()),
                            )
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(code) = &mut this.code {
                                    code.completion_index = n;
                                }
                                this.accept_completion(cx);
                            }))
                    }),
            );
        Some(match documentation {
            // Both are placed against the editor, so their parent covers it.
            Some(documentation) => div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(list)
                .child(documentation)
                .into_any_element(),
            None => list.into_any_element(),
        })
    }
    fn toggle_fold_row(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(code) = &mut self.code else {
            return;
        };
        if let Some(n) = code.folded.iter().position(|f| code.row(f.from) == row) {
            code.folded.remove(n);
        } else if let Some(fold) = code
            .analysis
            .folds
            .iter()
            .find(|f| code.row(f.from) == row)
            .cloned()
        {
            if self.selection.end > fold.from && self.selection.start < fold.to {
                self.selection = fold.from..fold.from;
            }
            code.carets.clear();
            code.block = None;
            code.folded.push(fold);
        }
        code.layout_width = None;
        cx.notify();
    }
    pub(super) fn fold(&mut self, _: &FoldCode, _: &mut Window, cx: &mut Context<Self>) {
        let Some(code) = &self.code else {
            cx.propagate();
            return;
        };
        let row = code.row(self.cursor());
        if !code.folded.iter().any(|f| code.row(f.from) == row) {
            self.toggle_fold_row(row, cx);
        }
    }
    pub(super) fn unfold(&mut self, _: &UnfoldCode, _: &mut Window, cx: &mut Context<Self>) {
        let Some(code) = &self.code else {
            cx.propagate();
            return;
        };
        let row = code.display_row(self.cursor());
        if code.fold_at(row).is_some() {
            self.toggle_fold_row(row, cx);
        }
    }
    pub(super) fn fold_all(&mut self, _: &FoldAll, _: &mut Window, cx: &mut Context<Self>) {
        let Some(code) = &mut self.code else {
            cx.propagate();
            return;
        };
        code.folded = code.analysis.folds.clone();
        code.folded.sort_by_key(|f| f.from);
        let mut end = 0;
        code.folded.retain(|f| {
            if f.from < end {
                false
            } else {
                end = f.to;
                true
            }
        });
        code.layout_width = None;
        code.carets.clear();
        code.block = None;
        self.selection = 0..0;
        cx.notify();
    }
    pub(super) fn unfold_all(&mut self, _: &UnfoldAll, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(code) = &mut self.code {
            code.folded.clear();
            code.layout_width = None;
            cx.notify();
        }
    }
    pub(super) fn code_fold_down(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) -> bool {
        let (Some(code), Some(bounds)) = (&self.code, self.bounds) else {
            return false;
        };
        if e.position.x < bounds.left() - px(14.)
            || e.position.x >= bounds.left()
            || e.position.y < bounds.top()
            || e.position.y > bounds.bottom()
        {
            return false;
        }
        let row = code.row_at_y((e.position.y - bounds.top() + self.scroll_y).as_f32());
        self.toggle_fold_row(row, cx);
        true
    }
    pub(crate) fn word_wrap(&self) -> bool {
        self.code.as_ref().is_some_and(|c| c.wrap)
    }
    pub(super) fn code_rail_hovered(&self) -> bool {
        self.code
            .as_ref()
            .is_some_and(|code| code.hovered || code.drag_offset.is_some())
    }
    pub(crate) fn editor_analysis(&self) -> &Analysis {
        &self.code.as_ref().unwrap().analysis
    }
    pub(crate) fn set_word_wrap(&mut self, wrap: bool, cx: &mut Context<Self>) {
        if let Some(code) = &mut self.code
            && code.wrap != wrap
        {
            code.wrap = wrap;
            code.layout_width = None;
            code.reveal = true;
            code.reveal_change = None;
            if wrap {
                self.scroll_x = px(0.);
            }
            cx.notify();
        }
    }
    pub(crate) fn set_editor_analysis(&mut self, analysis: Analysis, cx: &mut Context<Self>) {
        let caret = self.cursor();
        if let Some(code) = &mut self.code {
            code.folded.retain(|fold| analysis.folds.contains(fold));
            if code.reveal_change.is_some() {
                if let Some(index) = analysis
                    .changes
                    .iter()
                    .position(|change| change.from == caret)
                {
                    code.reveal_change = Some(index);
                } else {
                    code.reveal_change = None;
                    code.reveal = true;
                }
            }
            code.analysis = Arc::new(analysis);
            code.layout_width = None;
            cx.notify();
        }
    }
    /// Moves the caret to the start of the `index`th diff change and places
    /// the change in view with context above it on the next prepaint.
    pub(crate) fn reveal_change(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some((from, to)) = self
            .code
            .as_ref()
            .and_then(|code| code.analysis.changes.get(index))
            .map(|change| (change.from, change.to.max(change.from)))
        else {
            return;
        };
        self.unfold_range(&(from..to));
        self.select_range(from..from, cx);
        if let Some(code) = &mut self.code {
            code.reveal = false;
            code.reveal_change = Some(index);
        }
    }
    pub(crate) fn cursor_location(&self) -> (usize, usize) {
        let at = self.cursor();
        let row = self.code.as_ref().map_or(0, |c| c.row(at));
        let start = self.code.as_ref().map_or(0, |c| c.offsets[row]);
        (row + 1, self.content[start..at].chars().count() + 1)
    }
    pub(crate) fn editor_line_count(&self) -> usize {
        self.code.as_ref().map_or(1, |code| code.offsets.len())
    }
    pub(crate) fn reload_file(
        &mut self,
        text: String,
        preserve_viewport: bool,
        cx: &mut Context<Self>,
    ) {
        let selection = self.selection.clone();
        let scroll = point(self.scroll_x, self.scroll_y);
        // Read again from the new text, as it is loaded.
        if let Some(code) = &mut self.code {
            code.indent = None;
        }
        self.set_text(text, cx);
        self.reset_editor_history();
        if preserve_viewport {
            let clamp = |at: usize| {
                let mut at = at.min(self.content.len());
                while !self.content.is_char_boundary(at) {
                    at -= 1;
                }
                at
            };
            self.selection = clamp(selection.start)..clamp(selection.end);
            self.scroll_x = scroll.x;
            self.scroll_y = scroll.y;
            if let Some(code) = &mut self.code {
                code.clear_reveal();
            }
        } else {
            self.select_range(0..0, cx);
        }
    }
    pub(crate) fn reset_editor_history(&mut self) {
        self.history.clear();
    }
    pub(super) fn accept_code_edit(
        &self,
        range: &Range<usize>,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        use socode_core::files::document::{MAX_LINE_BYTES, MAX_TEXT_BYTES};
        if self.content.len() - range.len() + text.len() > MAX_TEXT_BYTES {
            cx.emit(Rejected("Edit exceeds the 2 MB file limit."));
            return false;
        }
        let start = self.content[..range.start].rfind('\n').map_or(0, |n| n + 1);
        let end = self.content[range.end..]
            .find('\n')
            .map_or(self.content.len(), |n| range.end + n);
        let changed = format!(
            "{}{}{}",
            &self.content[start..range.start],
            text,
            &self.content[range.end..end]
        );
        if changed.split('\n').any(|line| line.len() > MAX_LINE_BYTES) {
            cx.emit(Rejected("Edit exceeds the 16 KB line limit."));
            return false;
        }
        true
    }
    pub(super) fn map_code_folds(&mut self, range: &Range<usize>, inserted: usize) {
        if let Some(code) = &mut self.code {
            code.folded.retain_mut(|f| {
                if range.end <= f.from {
                    f.from = f.from + inserted - range.len();
                    f.to = f.to + inserted - range.len();
                    true
                } else {
                    range.start >= f.to
                }
            });
        }
    }
    pub(super) fn clear_folds(&mut self) {
        if let Some(code) = &mut self.code {
            code.folded.clear();
            code.layout_width = None;
        }
    }
    pub(super) fn folded_boundary(&self, at: usize, backwards: bool) -> Option<usize> {
        self.code.as_ref()?.folded.iter().find_map(|f| {
            if backwards && at == f.to {
                Some(f.from)
            } else if !backwards && at == f.from {
                Some(f.to)
            } else {
                None
            }
        })
    }
    pub(super) fn code_changed(&mut self) {
        if let Some(code) = &mut self.code {
            code.completions.clear();
            code.completion_task = None;
            code.completion_source = None;
            code.deleted_rows.clear();
            code.hovered_change = None;
            let old_offsets = std::mem::replace(
                &mut code.offsets,
                std::iter::once(0)
                    .chain(self.content.match_indices('\n').map(|(at, _)| at + 1))
                    .collect(),
            );
            code.visible.clear();
            code.reveal = true;
            code.reveal_change = None;
            code.change_spans.clear();
            code.max_width = px(0.);
            code.layout_width = None;
            code.tops = (0..=code.offsets.len())
                .map(|row| TOP_PADDING + row as f32 * self.line_height)
                .collect();
            // Carry the last results through the edit until fresh analysis
            // lands; clearing them would flash the whole buffer uncoloured.
            let previous = std::mem::replace(&mut code.text, self.content.clone());
            if let Some(edit) = crate::editor_analysis::Edit::between(&previous, &self.content) {
                code.analysis = Arc::new(code.analysis.remapped(edit));
                code.remap_decor(edit, &old_offsets, &self.content);
            }
            code.markers.clear();
            code.affinity.set(None);
            code.forget_goals();
            if code.indent.is_none() && !code.path.is_empty() {
                code.indent = Some(crate::code_editor::indent::Style::for_file(
                    &code.path,
                    &self.content,
                ));
            }
            // Only an edit made for every caret knows where the others go.
            if !std::mem::take(&mut code.keep_carets) {
                code.carets.clear();
            }
            code.block = None;
        }
    }
    pub(super) fn reveal_code(&mut self) {
        if let Some(code) = &mut self.code {
            code.reveal = true;
            code.reveal_change = None;
        }
    }
    pub(super) fn indent(&mut self, _: &Indent, w: &mut Window, cx: &mut Context<Self>) {
        if self.code.is_none() {
            cx.propagate();
            return;
        }
        if self.accept_completion_key(false, w, cx) {
            return;
        }
        if self.has_carets() {
            self.indent_carets(false, cx);
            return;
        }
        if self.selection.is_empty() {
            if self.expand_emmet(cx) {
                return;
            }
            let tab = self.tab_text(self.cursor());
            // A tab is no part of a typing run, even when it is one space.
            self.edit_kind = Some((EditKind::Other, None));
            self.replace_text_in_range(None, &tab, w, cx);
        } else {
            self.indent_lines(false, w, cx);
        }
    }
    pub(super) fn outdent(&mut self, _: &Outdent, w: &mut Window, cx: &mut Context<Self>) {
        if self.code.is_none() {
            cx.propagate();
            return;
        }
        if self.has_carets() {
            self.indent_carets(true, cx);
            return;
        }
        self.indent_lines(true, w, cx);
    }
    fn indent_lines(&mut self, outdent: bool, _: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            return;
        }
        let selection = self.selection.clone();
        let start = self.content[..selection.start]
            .rfind('\n')
            .map_or(0, |at| at + 1);
        let last = if selection.end > selection.start
            && self.content.as_bytes().get(selection.end - 1) == Some(&b'\n')
        {
            selection.end - 1
        } else {
            selection.end
        };
        let end = self.content[last..]
            .find('\n')
            .map_or(self.content.len(), |n| last + n);
        let mut rows = Vec::new();
        let mut at = start;
        for line in self.content[start..end].split('\n') {
            rows.push(at..at + line.len());
            at += line.len() + 1;
        }
        let edits = self.shift_rows(rows.into_iter(), outdent);
        if edits.is_empty() {
            return;
        }
        // Where an offset lands: a caret inside removed indent goes to the
        // start of its line, one at an insertion goes after it.
        let moved = |at: usize, grows: bool| {
            let mut delta = 0isize;
            for (range, text) in &edits {
                if at < range.start || (at == range.start && !grows) {
                    break;
                }
                if at < range.end {
                    return (range.start as isize + delta) as usize;
                }
                delta += text.len() as isize - range.len() as isize;
            }
            (at as isize + delta) as usize
        };
        let caret = moved(selection.start, selection.is_empty());
        let selected = moved(start, false)..moved(end, true);
        let mut text = String::new();
        let mut at = start;
        for (range, insert) in &edits {
            text.push_str(&self.content[at..range.start]);
            text.push_str(insert);
            at = range.end;
        }
        text.push_str(&self.content[at..end]);
        self.manual_scroll = false;
        self.replace_bytes(start..end, &text, 0, cx);
        if selection.is_empty() {
            self.move_to(caret, cx);
        } else {
            self.select_range(selected, cx);
        }
    }
    pub(super) fn code_position(&self, at: usize) -> Point<Pixels> {
        let code = self.code.as_ref().unwrap();
        let row = code.display_row(at);
        let p = code
            .visible
            .iter()
            .find(|(ix, _)| *ix == row)
            .map(|(_, line)| {
                line_position(
                    line,
                    code.display_offset(row, at),
                    self.line_height(),
                    code.affinity.get() == Some((at, true)),
                )
            })
            .unwrap_or_default();
        p + point(px(0.), px(code.top(row, self.line_height)))
    }
    pub(super) fn code_index(&self, p: Point<Pixels>) -> usize {
        let code = self.code.as_ref().unwrap();
        let row = code.row_at_y(p.y.as_f32());
        let start = code.offsets[row];
        let at = code
            .visible
            .iter()
            .find(|(ix, _)| *ix == row)
            .map_or(start, |(_, line)| {
                code.source_offset(
                    row,
                    line.closest_index_for_position(
                        point(p.x, p.y - px(code.top(row, self.line_height))),
                        self.line_height(),
                    )
                    .unwrap_or_else(|ix| ix),
                )
            });
        if let Some((_, line)) = code.visible.iter().find(|(ix, _)| *ix == row) {
            let local_y = (p.y.as_f32() - code.top(row, self.line_height)).max(0.);
            let downstream = line_position(
                line,
                code.display_offset(row, at),
                self.line_height(),
                false,
            );
            code.affinity.set(Some((
                at,
                (local_y / self.line_height).floor()
                    < (downstream.y.as_f32() / self.line_height).floor(),
            )));
        }
        at
    }
    pub(super) fn code_scroll(
        &mut self,
        e: &gpui::ScrollWheelEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(code) = &mut self.code {
            let delta = e.delta.pixel_delta(px(self.line_height));
            let height = self.bounds.map_or(px(0.), |b| b.size.height);
            self.scroll_y = (self.scroll_y - delta.y)
                .max(px(0.))
                .min((px(code.total()) - height).max(px(0.)));
            self.scroll_x = (self.scroll_x - delta.x).max(px(0.)).min(code.max_width);
            self.user_scroll = self.user_scroll.wrapping_add(1);
            code.clear_reveal();
            cx.stop_propagation();
            cx.notify();
        }
    }
    pub(super) fn code_scrollbar_down(
        &mut self,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(code) = &mut self.code else {
            return false;
        };
        let Some(rail) = code.rail.filter(|b| b.contains(&e.position)) else {
            return false;
        };
        cx.stop_propagation();
        if let Some(marker) = code
            .markers
            .iter()
            .rev()
            .find(|m| m.bounds.contains(&e.position))
            .cloned()
        {
            if marker.diagnostic {
                self.move_to(marker.pos, cx);
            }
            let code = self.code.as_mut().unwrap();
            let row = code.row(marker.pos);
            self.scroll_y =
                px((code.top(row, self.line_height) - rail.size.height.as_f32() / 2.).max(0.));
            self.user_scroll = self.user_scroll.wrapping_add(1);
            code.clear_reveal();
            w.focus(&self.focus, cx);
        } else {
            let metrics = Metrics::new(
                self.scroll_y.as_f32(),
                code.total(),
                rail.size.height.as_f32(),
                rail.size.height.as_f32(),
            );
            if !metrics.scrollable {
                return true;
            }
            let y = (e.position.y - rail.top()).as_f32();
            let offset = if e.position.x >= rail.left() + px(3.)
                && e.position.x <= rail.right() - px(3.)
                && y >= metrics.thumb_top
                && y <= metrics.thumb_top + metrics.thumb_height
            {
                y - metrics.thumb_top
            } else {
                metrics.thumb_height / 2.
            };
            code.drag_offset = Some(offset);
            self.scroll_y = px(metrics.scroll_from_pointer(y, offset));
            self.user_scroll = self.user_scroll.wrapping_add(1);
            code.clear_reveal();
        }
        cx.notify();
        true
    }
    pub(super) fn code_scrollbar_move(
        &mut self,
        e: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(code) = &mut self.code else {
            return false;
        };
        let Some(rail) = code.rail else {
            return false;
        };
        let hovered = rail.contains(&e.position);
        if code.hovered != hovered {
            code.hovered = hovered;
            cx.notify();
        }
        let marker = code
            .markers
            .iter()
            .rposition(|m| m.bounds.contains(&e.position) && !m.message.is_empty());
        if code.hovered_marker != marker {
            code.hovered_marker = marker;
            cx.notify();
        }
        if let Some(offset) = code.drag_offset {
            if e.pressed_button != Some(MouseButton::Left) {
                code.drag_offset = None;
                return false;
            }
            let metrics = Metrics::new(
                self.scroll_y.as_f32(),
                code.total(),
                rail.size.height.as_f32(),
                rail.size.height.as_f32(),
            );
            self.scroll_y =
                px(metrics.scroll_from_pointer((e.position.y - rail.top()).as_f32(), offset));
            self.user_scroll = self.user_scroll.wrapping_add(1);
            code.clear_reveal();
            cx.notify();
            return true;
        }
        false
    }
    pub(super) fn code_max_scroll_y(&self) -> Pixels {
        let height = self.bounds.map_or(px(0.), |b| b.size.height);
        self.code
            .as_ref()
            .map_or(px(0.), |code| (px(code.total()) - height).max(px(0.)))
    }
    pub(super) fn code_scrollbar_up(&mut self) {
        if let Some(code) = &mut self.code {
            code.drag_offset = None;
        }
    }
    pub(super) fn code_hover(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let (Some(code), Some(bounds)) = (&mut self.code, self.bounds) else {
            return;
        };
        if !code.diff {
            return;
        }
        let y = (e.position.y - bounds.top() + self.scroll_y).as_f32();
        let row = code.row_at_y(y);
        let hovered = if e.position.x >= bounds.left() - px(code.gutter())
            && e.position.x <= bounds.right()
            && e.position.y >= bounds.top()
            && e.position.y <= bounds.bottom()
        {
            code.analysis
                .changes
                .iter()
                .position(|c| code.row(c.from) <= row && code.row(c.to) >= row)
        } else {
            None
        };
        if hovered != code.hovered_change {
            code.hovered_change = hovered;
            cx.notify();
        }
    }
    pub(super) fn hunk_actions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let code = self.code.as_ref()?;
        let index = code.hovered_change?;
        let change = code.analysis.changes.get(index)?;
        let row = code.row(change.from);
        let top = (code.top(row, self.line_height) - self.scroll_y.as_f32()).max(0.);
        Some(
            div()
                .id("editor-hunk-actions")
                .absolute()
                .left(px(code.gutter() - 18.))
                .top(px(top))
                .w(px(18.))
                .flex()
                .flex_col()
                .overflow_hidden()
                .rounded(px(4.))
                .border_1()
                .border_color(crate::theme::content(0.14))
                .bg(crate::theme::shell_fill().opacity(0.92))
                .shadow_md()
                .when(code.can_stage, |d| {
                    d.child(
                        crate::right_panel::icon_action(
                            "stage-change",
                            "Stage change",
                            "plus",
                            true,
                        )
                        .size(px(18.))
                        .on_click(
                            cx.listener(move |_, _, _, cx| cx.emit(CodeAction::Stage(index))),
                        ),
                    )
                })
                .child(
                    crate::right_panel::icon_action(
                        "revert-change",
                        "Revert change",
                        "rotate-ccw",
                        true,
                    )
                    .size(px(18.))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(CodeAction::Revert(index)))),
                )
                .into_any_element(),
        )
    }
    pub(super) fn code_tooltip(&self) -> Option<AnyElement> {
        let code = self.code.as_ref()?;
        let marker = code.markers.get(code.hovered_marker?)?;
        let rail = code.rail?;
        Some(
            div()
                .absolute()
                .right(px(WIDTH + 6.))
                .top(
                    (marker.bounds.top() - rail.top())
                        .min((rail.size.height - px(32.)).max(px(0.))),
                )
                .max_w(px(360.))
                .px_2()
                .py_1()
                .rounded_md()
                .bg(crate::theme::pane_fill())
                .border_1()
                .border_color(crate::theme::content(0.14))
                .text_size(px(12.))
                .text_color(crate::theme::content(1.))
                .child(marker.message.clone())
                .into_any_element(),
        )
    }
}

// GPUI resolves an index at a soft boundary to the end of the previous row.
// Keep the clicked/navigation side of that boundary for the caret and IME.
fn line_position(line: &WrappedLine, at: usize, lh: Pixels, upstream: bool) -> Point<Pixels> {
    if !upstream {
        for (row, boundary) in line.wrap_boundaries().iter().enumerate() {
            let glyph = &line.runs()[boundary.run_ix].glyphs[boundary.glyph_ix];
            if glyph.index == at {
                return point(px(0.), lh * (row + 1));
            }
        }
    }
    line.position_for_index(at, lh).unwrap_or_default()
}

fn paint_rail(
    i: &Input,
    rail: Bounds<Pixels>,
    scroll: Pixels,
    w: &mut Window,
    cx: &App,
) -> Vec<MarkerHit> {
    let code = i.code.as_ref().unwrap();
    let height = rail.size.height.as_f32();
    let total = code.total().max(1.);
    let metrics = Metrics::new(scroll.as_f32(), total, height, height);
    let mut markers = Vec::new();
    w.with_content_mask(Some(ContentMask { bounds: rail }), |w| {
        w.paint_quad(fill(
            Bounds::new(rail.origin, size(px(1.), rail.size.height)),
            crate::theme::content(0.07),
        ));
        if metrics.scrollable {
            w.paint_quad(
                fill(
                    Bounds::new(
                        rail.origin + point(px(3.), px(metrics.thumb_top)),
                        size(px(WIDTH - 6.), px(metrics.thumb_height)),
                    ),
                    crate::theme::content(if code.hovered || code.drag_offset.is_some() {
                        0.38 * 0.88
                    } else {
                        0.30 * 0.72
                    }),
                )
                .corner_radii(px(2.)),
            );
        }
        // Exactly one diagnostic per logical line, strongest severity wins.
        // Outside diagnostics share the rows; `Ok` indexes the editor's own
        // list and `Err` the outside one, so only a row's winner is copied.
        let mut diagnostics = std::collections::BTreeMap::new();
        let outside = code.decor.as_ref().map_or(&[][..], |d| &d.diagnostics[..]);
        let own = code
            .analysis
            .diagnostics
            .iter()
            .enumerate()
            .map(|(n, d)| (d.from, Severity::parse(&d.severity), Ok(n)));
        let outside_marks = outside
            .iter()
            .enumerate()
            .map(|(n, d)| (d.range.start, d.severity, Err(n)));
        for (from, severity, which) in own.chain(outside_marks) {
            let row = code.row(from);
            let current = diagnostics.entry(row).or_insert((from, severity, which));
            if severity > current.1 {
                *current = (from, severity, which);
            }
        }
        for (row, (from, severity, which)) in diagnostics {
            let bounds = Bounds::new(
                rail.origin
                    + point(
                        px(3.),
                        px(row as f32 / code.offsets.len().max(1) as f32 * height),
                    ),
                size(px(WIDTH - 5.), px(3.)),
            );
            w.paint_quad(fill(bounds, severity.color()).corner_radii(px(1.)));
            markers.push(MarkerHit {
                bounds,
                pos: from,
                diagnostic: true,
                message: match which {
                    Ok(n) => code.analysis.diagnostics[n].message.clone().into(),
                    Err(n) => outside[n].label().clone(),
                },
            });
        }
        let cursor_y = code.row(i.cursor()) as f32 / code.offsets.len().max(1) as f32 * height;
        let mut cursor_color = crate::theme::accent_color();
        cursor_color.a *= if i.focus.is_focused(w) { 1. } else { 0.6 };
        w.paint_quad(fill(
            Bounds::new(
                rail.origin + point(px(0.), px(cursor_y)),
                size(rail.size.width, px(2.)),
            ),
            cursor_color,
        ));
        let (add, del) = crate::editor_scrollbar::diff_colors(cx);
        // Git's layer is above the cursor/diagnostic layer in editorGit.ts.
        for change in &code.analysis.changes {
            let row = code.row(change.from);
            let top = code.top(row, i.line_height);
            let bottom = if change.kind == "del" {
                top + change.deleted.max(1) as f32 * i.line_height
            } else {
                code.top(code.row(change.to.saturating_sub(1)) + 1, i.line_height)
            };
            let bounds = Bounds::new(
                rail.origin + point(px(3.), px(top / total * height)),
                size(
                    px(WIDTH - 5.),
                    px(((bottom - top).max(0.) / total * height).max(3.)),
                ),
            );
            if change.kind == "mod" {
                let half = bounds.size.width / 2.;
                w.paint_quad(
                    fill(
                        Bounds::new(bounds.origin, size(half, bounds.size.height)),
                        rgb(del),
                    )
                    .corner_radii(px(1.)),
                );
                w.paint_quad(
                    fill(
                        Bounds::new(
                            bounds.origin + point(half, px(0.)),
                            size(half, bounds.size.height),
                        ),
                        rgb(add),
                    )
                    .corner_radii(px(1.)),
                );
            } else {
                w.paint_quad(
                    fill(bounds, rgb(if change.kind == "del" { del } else { add }))
                        .corner_radii(px(1.)),
                );
            }
            markers.push(MarkerHit {
                bounds,
                pos: change.from,
                diagnostic: false,
                message: SharedString::default(),
            });
        }
    });
    markers
}

/// Fills behind `range` of a row when it sits on one line of the row.
#[allow(clippy::too_many_arguments)]
fn paint_span(
    code: &Code,
    line: &WrappedLine,
    row: usize,
    range: Range<usize>,
    origin: Point<Pixels>,
    lh: Pixels,
    color: Hsla,
    w: &mut Window,
) {
    let a = code.display_offset(row, range.start).min(line.len());
    let b = code.display_offset(row, range.end).min(line.len());
    if a < b {
        let a = line_position(line, a, lh, false);
        let b = line.position_for_index(b, lh).unwrap_or_default();
        if a.y == b.y {
            w.paint_quad(fill(
                Bounds::new(origin + a, size((b.x - a.x).max(px(2.)), lh)),
                color,
            ));
        }
    }
}

/// Draws the declarations pinned at the top of the view over the code, and
/// answers where each was drawn, for presses on them.
fn paint_sticky(
    bounds: Bounds<Pixels>,
    state: &CodePaint,
    lh: Pixels,
    w: &mut Window,
    cx: &mut App,
) -> Vec<(Bounds<Pixels>, usize)> {
    let Some(last) = state.sticky.last() else {
        return Vec::new();
    };
    let area = Bounds::new(
        bounds.origin,
        size(bounds.size.width - px(WIDTH), bounds.size.height),
    );
    let text_left = state.text_bounds.left();
    let mut hits = Vec::new();
    w.with_content_mask(Some(ContentMask { bounds: area }), |w| {
        for (sticky, line) in &state.sticky {
            let top = bounds.top() + px(sticky.y);
            let row = Bounds::new(point(area.left(), top), size(area.size.width, lh));
            w.paint_quad(fill(row, crate::theme::background_base()));
            w.paint_quad(fill(row, crate::theme::content(0.04)));
            let number: SharedString = (sticky.row + 1).to_string().into();
            let number = plain_line(&number, None, 11., w, crate::theme::content(0.3));
            let _ = number.paint(
                point(text_left - px(26.) - number.width(), top),
                lh,
                TextAlign::Left,
                None,
                w,
                cx,
            );
            let text = Bounds::new(
                point(text_left, top),
                size(state.text_bounds.size.width, lh),
            );
            w.with_content_mask(Some(ContentMask { bounds: text }), |w| {
                let _ = line.paint(
                    point(text_left - state.scroll.x, top),
                    lh,
                    TextAlign::Left,
                    None,
                    w,
                    cx,
                );
            });
            let visible = Bounds::from_corners(
                point(row.left(), row.top().max(bounds.top())),
                row.bottom_right(),
            );
            if visible.size.height > px(0.) {
                hits.push((visible, sticky.target));
            }
        }
        w.paint_quad(fill(
            Bounds::new(
                point(area.left(), bounds.top() + px(last.0.y) + lh),
                size(area.size.width, px(1.)),
            ),
            crate::theme::content(0.12),
        ));
    });
    hits
}

pub(super) struct CodeElement {
    pub input: Entity<Input>,
}
pub(super) struct CodePaint {
    lines: Vec<(usize, WrappedLine)>,
    deleted: Vec<(f32, WrappedLine, usize)>,
    scroll: Point<Pixels>,
    text_bounds: Bounds<Pixels>,
    /// The declarations pinned at the top, with their first line shaped.
    sticky: Vec<(reading::Sticky, WrappedLine)>,
    /// The other places of the word under the caret, in the visible rows.
    occurrences: Vec<Range<usize>>,
    /// The bracket the caret touches and its partner.
    brackets: Option<(usize, usize)>,
}
impl IntoElement for CodeElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
fn plain_line(
    text: &str,
    width: Option<Pixels>,
    font_size: f32,
    w: &mut Window,
    color: Hsla,
) -> WrappedLine {
    w.text_system()
        .shape_text(
            text.to_owned().into(),
            px(font_size),
            &[TextRun {
                len: text.len(),
                font: gpui::font(crate::fonts::mono()),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            width,
            None,
        )
        .unwrap()
        .remove(0)
}
fn token_line(
    text: &str,
    tokens: &[crate::editor_analysis::Token],
    width: Option<Pixels>,
    font_size: f32,
    w: &mut Window,
) -> WrappedLine {
    let base = TextRun {
        len: 0,
        font: gpui::font(crate::fonts::mono()),
        color: crate::theme::content(1.),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let mut runs = Vec::new();
    let mut at = 0;
    for token in tokens {
        if token.from > at {
            runs.push(TextRun {
                len: token.from - at,
                ..base.clone()
            });
        }
        runs.push(TextRun {
            len: token.to - token.from,
            color: crate::theme::syntax_color(&token.kind),
            ..base.clone()
        });
        at = token.to;
    }
    if at < text.len() || runs.is_empty() {
        runs.push(TextRun {
            len: text.len() - at,
            ..base
        });
    }
    w.text_system()
        .shape_text(text.to_owned().into(), px(font_size), &runs, width, None)
        .unwrap()
        .remove(0)
}
fn shape(i: &Input, row: usize, width: Option<Pixels>, w: &mut Window) -> WrappedLine {
    let code = i.code.as_ref().unwrap();
    let start = code.offsets[row];
    let end = code.source_end(row, i.content.len());
    let text: SharedString = if let Some(fold) = code.fold_at(row) {
        format!(
            "{}…{}",
            &i.content[start..fold.from],
            &i.content[fold.to..end]
        )
        .into()
    } else {
        i.content[start..end].to_string().into()
    };
    let base = TextRun {
        len: text.len(),
        font: gpui::font(crate::fonts::mono()),
        color: crate::theme::content(1.),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let mut runs = Vec::new();
    let tokens = &code.analysis.tokens;
    let first = tokens.partition_point(|t| t.to <= start);
    let mut spans = Vec::new();
    for token in tokens.iter().skip(first).take_while(|t| t.from < end) {
        let from = token.from.max(start);
        let to = token.to.min(end);
        let color = crate::theme::syntax_color(&token.kind);
        if let Some(fold) = code.fold_at(row) {
            if from < fold.from {
                spans.push((from - start, to.min(fold.from) - start, color));
            }
            if to > fold.to {
                spans.push((
                    code.display_offset(row, from.max(fold.to)),
                    code.display_offset(row, to),
                    color,
                ));
            }
        } else {
            spans.push((from - start, to - start, color));
        }
    }
    if let Some(fold) = code.fold_at(row) {
        spans.push((
            fold.from - start,
            fold.from - start + "…".len(),
            crate::theme::content(0.4),
        ));
    }
    spans.sort_by_key(|s| s.0);
    let mut at = 0;
    for (from, to, color) in spans {
        if from > at {
            runs.push(TextRun {
                len: from - at,
                ..base.clone()
            });
        }
        if to > from {
            runs.push(TextRun {
                len: to - from,
                color,
                ..base.clone()
            });
        }
        at = to;
    }
    if at < text.len() || runs.is_empty() {
        runs.push(TextRun {
            len: text.len() - at,
            ..base
        });
    }
    if let Some(marked) = &i.marked {
        let marked = marked.start.saturating_sub(start).min(text.len())
            ..marked.end.saturating_sub(start).min(text.len());
        if !marked.is_empty() {
            let mut at = 0;
            let mut decorated = Vec::new();
            for run in runs {
                let end = at + run.len;
                let a = marked.start.clamp(at, end);
                let b = marked.end.clamp(at, end);
                if at < a {
                    decorated.push(TextRun {
                        len: a - at,
                        ..run.clone()
                    });
                }
                if a < b {
                    decorated.push(TextRun {
                        len: b - a,
                        underline: Some(UnderlineStyle {
                            color: Some(run.color),
                            thickness: px(1.),
                            wavy: false,
                        }),
                        ..run.clone()
                    });
                }
                if b < end {
                    decorated.push(TextRun {
                        len: end - b,
                        ..run
                    });
                }
                at = end;
            }
            runs = decorated;
        }
    }
    for (range, severity) in code
        .diagnostic_ranges()
        .filter(|_| code.fold_at(row).is_none())
    {
        if range.end <= start || range.start >= end {
            continue;
        }
        let from = range.start.saturating_sub(start).min(text.len());
        let to = range.end.saturating_sub(start).min(text.len());
        let mut at = 0;
        let mut decorated = Vec::new();
        for run in runs {
            let end = at + run.len;
            let a = from.clamp(at, end);
            let b = to.clamp(at, end);
            if at < a {
                decorated.push(TextRun {
                    len: a - at,
                    ..run.clone()
                });
            }
            if a < b {
                decorated.push(TextRun {
                    len: b - a,
                    underline: Some(UnderlineStyle {
                        color: Some(severity.color()),
                        thickness: px(1.),
                        wavy: true,
                    }),
                    ..run.clone()
                });
            }
            if b < end {
                decorated.push(TextRun {
                    len: end - b,
                    ..run
                });
            }
            at = end;
        }
        runs = decorated;
    }
    w.text_system()
        .shape_text(text, px(i.font_size), &runs, width, None)
        .unwrap()
        .remove(0)
}
impl Element for CodeElement {
    type RequestLayoutState = ();
    type PrepaintState = CodePaint;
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
        style.size.height = relative(1.).into();
        (w.request_layout(style, [], cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) -> CodePaint {
        // Measure wrapped block heights only when the document or pane width
        // changes. Short lines use a conservative UTF-8 byte-width bound;
        // offscreen lines do not retain glyph runs.
        self.input.update(cx, |i, _| {
            let code = i.code.as_ref().unwrap();
            let gutter = px(code.gutter());
            let width = (bounds.size.width - gutter - px(WIDTH + 12.)).max(px(1.));
            if code.layout_width != Some(width) {
                let mut tops = Vec::with_capacity(code.offsets.len() + 1);
                let mut row_bottoms = Vec::with_capacity(code.offsets.len());
                let mut y = TOP_PADDING;
                let mut deleted_rows = Vec::new();
                let mut deleted_tops = vec![None; code.analysis.changes.len()];
                let mut deletion_changes = code
                    .analysis
                    .changes
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.kind != "add")
                    .peekable();
                let sample = w.text_system().shape_line(
                    "M".into(),
                    px(i.font_size),
                    &[TextRun {
                        len: 1,
                        font: gpui::font(crate::fonts::mono()),
                        color: crate::theme::content(1.),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }],
                    None,
                );
                let char_width = sample.width.as_f32();
                for row in 0..code.offsets.len() {
                    while deletion_changes
                        .peek()
                        .is_some_and(|(_, c)| code.row(c.from) < row)
                    {
                        deletion_changes.next();
                    }
                    if !code.hidden(row) && code.diff {
                        while deletion_changes
                            .peek()
                            .is_some_and(|(_, c)| code.row(c.from) == row)
                        {
                            let (change_ix, change) = deletion_changes.next().unwrap();
                            deleted_tops[change_ix] = Some(y);
                            let mut offset = 0;
                            for (n, text) in change
                                .original
                                .strip_suffix('\n')
                                .unwrap_or(&change.original)
                                .split('\n')
                                .enumerate()
                            {
                                let tokens: Vec<_> = change
                                    .tokens
                                    .iter()
                                    .filter(|t| t.to > offset && t.from < offset + text.len())
                                    .map(|t| crate::editor_analysis::Token {
                                        from: t.from.saturating_sub(offset),
                                        to: t.to.min(offset + text.len()) - offset,
                                        kind: t.kind.clone(),
                                    })
                                    .collect();
                                offset += text.len() + 1;
                                let line = token_line(
                                    text,
                                    &tokens,
                                    code.wrap.then_some(width),
                                    i.font_size,
                                    w,
                                );
                                let height = line.size(i.line_height()).height.as_f32();
                                deleted_rows.push((
                                    y,
                                    height,
                                    text.to_owned(),
                                    change.old_line + n,
                                    tokens,
                                ));
                                y += height;
                            }
                        }
                    }
                    tops.push(y);
                    if code.hidden(row) {
                        row_bottoms.push(y);
                        continue;
                    }
                    let start = code.offsets[row];
                    let end = code.offsets.get(row + 1).map_or(i.content.len(), |n| n - 1);
                    let text = &i.content[start..end];
                    let short = !text.contains('\t') && sample.width * text.len() <= width;
                    y += if !code.wrap || short {
                        i.line_height
                    } else {
                        shape(i, row, Some(width), w)
                            .size(i.line_height())
                            .height
                            .as_f32()
                    };
                    row_bottoms.push(y);
                }
                tops.push(y);
                let change_spans: Vec<ChangeSpan> = code
                    .analysis
                    .changes
                    .iter()
                    .enumerate()
                    .map(|(ix, change)| {
                        let first = code.display_row(change.from);
                        let top = deleted_tops[ix].unwrap_or(tops[first]);
                        let first_bottom = if change.kind == "del" {
                            tops[first] + i.line_height
                        } else {
                            row_bottoms[first]
                        };
                        let bottom = if change.kind == "del" {
                            first_bottom
                        } else {
                            let last = code.display_row(change.to).max(first);
                            row_bottoms[last]
                        };
                        ChangeSpan {
                            top,
                            first_bottom,
                            bottom,
                        }
                    })
                    .collect();
                let code = i.code.as_mut().unwrap();
                code.char_width = char_width;
                code.tops = tops;
                code.deleted_rows = deleted_rows;
                code.change_spans = change_spans;
                code.layout_width = Some(width);
            }
        });
        let i = self.input.read(cx);
        let code = i.code.as_ref().unwrap();
        let gutter = px(code.gutter());
        let text_bounds = Bounds::new(
            bounds.origin + point(gutter, px(0.)),
            size(
                (bounds.size.width - gutter - px(WIDTH + 12.)).max(px(1.)),
                bounds.size.height,
            ),
        );
        let wrap = code.wrap.then_some(text_bounds.size.width);
        let mut scroll = point(i.scroll_x, i.scroll_y);
        if let Some(span) = code.reveal_change.and_then(|ix| code.change_spans.get(ix)) {
            let height = bounds.size.height.as_f32();
            let lh = i.line_height;
            if span.bottom <= height {
                scroll.y = px(0.);
            } else {
                let lead = span.first_bottom - span.top;
                let room = if lead <= height {
                    height - lead
                } else {
                    (height - lh).max(0.)
                };
                let context = (4. * lh).min(room);
                let mut target = (span.top - context).max(0.);
                let sticky_bottom = code
                    .sticky_lines(target, lh)
                    .last()
                    .map_or(0., |s| s.y + lh);
                if sticky_bottom > span.top - target && sticky_bottom < height {
                    target = (span.top - sticky_bottom).max(0.);
                }
                scroll.y = px(target);
            }
            scroll.x = px(0.);
        } else if code.reveal {
            let row = code.display_row(i.cursor());
            let caret_line = shape(i, row, wrap, w);
            let p = line_position(
                &caret_line,
                code.display_offset(row, i.cursor()),
                i.line_height(),
                code.affinity.get() == Some((i.cursor(), true)),
            );
            let y = px(code.top(row, i.line_height)) + p.y;
            let margin = px(code.scroll_margin(i.line_height, bounds.size.height.as_f32()));
            if y - margin < scroll.y {
                scroll.y = y - margin;
            }
            if y + i.line_height() + margin > scroll.y + bounds.size.height {
                scroll.y = y + i.line_height() + margin - bounds.size.height;
            }
            if p.x < scroll.x {
                scroll.x = p.x;
            }
            if p.x + px(8.) > scroll.x + text_bounds.size.width {
                scroll.x = p.x + px(8.) - text_bounds.size.width;
            }
        }
        if code.wrap {
            scroll.x = px(0.);
        }
        scroll.y = scroll
            .y
            .max(px(0.))
            .min((px(code.total()) - bounds.size.height).max(px(0.)));
        let start = code.row_at_y(scroll.y.as_f32());
        let end =
            (code.row_at_y((scroll.y + bounds.size.height).as_f32()) + 2).min(code.offsets.len());
        let lines = (start..end)
            .filter(|row| !code.hidden(*row))
            .map(|row| (row, shape(i, row, wrap, w)))
            .collect();
        let deleted = code
            .deleted_rows
            .iter()
            .filter(|(top, height, _, _, _)| {
                *top + *height >= scroll.y.as_f32()
                    && *top < (scroll.y + bounds.size.height).as_f32()
            })
            .map(|(top, _, text, number, tokens)| {
                (
                    *top,
                    token_line(text, tokens, wrap, i.font_size, w),
                    *number,
                )
            })
            .collect();
        let sticky = code
            .sticky_lines(scroll.y.as_f32(), i.line_height)
            .into_iter()
            .map(|sticky| {
                let line = shape(i, sticky.row, None, w);
                (sticky, line)
            })
            .collect();
        CodePaint {
            lines,
            deleted,
            scroll,
            text_bounds,
            sticky,
            occurrences: i.visible_occurrences(start..end),
            brackets: i.bracket_marks(),
        }
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        state: &mut CodePaint,
        w: &mut Window,
        cx: &mut App,
    ) {
        paint_drag_listener(&self.input, w, cx);
        let i = self.input.read(cx);
        let code = i.code.as_ref().unwrap();
        let lh = i.line_height();
        // The primary caret first, then the others.
        let primary = (i.selection.clone(), i.cursor());
        let carets: Vec<(Range<usize>, usize)> = std::iter::once(primary)
            .chain(code.carets.iter().map(|c| {
                let range = i.clip_range(c.range.clone());
                (range, i.clip_offset(c.head()))
            }))
            .collect();
        let focused = i.focus.is_focused(w);
        let line_height = i.line_height;
        let code_affinity = code.affinity.get();
        let starts: Vec<_> = state
            .lines
            .iter()
            .map(|(row, _)| code.offsets[*row])
            .collect();
        let tops: Vec<_> = state
            .lines
            .iter()
            .map(|(row, _)| code.top(*row, line_height))
            .collect();
        let rail = Bounds::new(
            point(bounds.right() - px(WIDTH), bounds.top()),
            size(px(WIDTH), bounds.size.height),
        );
        let markers = paint_rail(i, rail, state.scroll.y, w, cx);
        let content_len = i.content.len();
        let guides = i.indent_guides(state.lines.iter().map(|(row, _)| *row));
        let guide_step = code.indent.map_or(0., |style| style.width as f32) * code.char_width;
        let mut painted_rows = 0usize;
        let mut snapshot = Code::new();
        snapshot.offsets = code.offsets.clone();
        snapshot.tops = code.tops.clone();
        snapshot.folded = code.folded.clone();
        snapshot.analysis = code.analysis.clone();
        snapshot.search_matches = code.search_matches.clone();
        snapshot.diff = code.diff;
        snapshot.decor = code.decor.clone();
        let code = &snapshot;
        w.handle_input(
            &i.focus,
            ElementInputHandler::new(state.text_bounds, self.input.clone()),
            cx,
        );
        w.with_content_mask(Some(ContentMask { bounds }), |w| {
            if let Some(decor) = &code.decor {
                let left = state.text_bounds.left() - px(code.gutter());
                for ((row, line), top) in state.lines.iter().zip(&tops) {
                    let row_bounds = Bounds::new(
                        point(left, bounds.top() + px(*top) - state.scroll.y),
                        size(bounds.right() - px(WIDTH) - left, line.size(lh).height),
                    );
                    gutter::paint_row(decor, *row, row_bounds, lh, w);
                    gutter::paint_annotation(decor, *row, row_bounds, lh, w, cx);
                }
            }
            if code.diff {
                for (top, line, number) in &state.deleted {
                    let y = bounds.top() + px(*top) - state.scroll.y;
                    w.paint_quad(fill(
                        Bounds::new(
                            point(bounds.left(), y),
                            size(bounds.size.width - px(WIDTH), line.size(lh).height),
                        ),
                        crate::theme::diff_background(false, false),
                    ));
                    w.paint_quad(fill(
                        Bounds::new(
                            point(bounds.left(), y),
                            size(px(code.gutter() - 22.), line.size(lh).height),
                        ),
                        crate::theme::diff_background(false, true),
                    ));
                    let number = plain_line(
                        &number.to_string(),
                        None,
                        11.,
                        w,
                        crate::theme::diff_foreground(false),
                    );
                    let _ = number.paint(
                        point(state.text_bounds.left() - px(26.) - number.width(), y),
                        lh,
                        TextAlign::Left,
                        None,
                        w,
                        cx,
                    );
                    let minus = plain_line("−", None, 12., w, crate::theme::diff_foreground(false));
                    let _ = minus.paint(
                        point(state.text_bounds.left() - px(12.), y),
                        lh,
                        TextAlign::Left,
                        None,
                        w,
                        cx,
                    );
                }
                for ((row, line), top) in state.lines.iter().zip(&tops) {
                    let start = code.offsets[*row];
                    if code
                        .analysis
                        .changes
                        .iter()
                        .any(|c| c.kind != "del" && start >= c.from && start <= c.to)
                    {
                        let y = bounds.top() + px(*top) - state.scroll.y;
                        w.paint_quad(fill(
                            Bounds::new(
                                point(bounds.left(), y),
                                size(bounds.size.width - px(WIDTH), line.size(lh).height),
                            ),
                            crate::theme::diff_background(true, false),
                        ));
                        let plus =
                            plain_line("+", None, 12., w, crate::theme::diff_foreground(true));
                        let _ = plus.paint(
                            point(state.text_bounds.left() - px(12.), y),
                            lh,
                            TextAlign::Left,
                            None,
                            w,
                            cx,
                        );
                    }
                }
            }
            for ((row, shaped), top) in state.lines.iter().zip(&tops) {
                if code.analysis.folds.iter().any(|f| code.row(f.from) == *row) {
                    let arrow: SharedString = if code.fold_at(*row).is_some() {
                        "›"
                    } else {
                        "⌄"
                    }
                    .into();
                    let arrow_line = w.text_system().shape_line(
                        arrow,
                        px(12.),
                        &[TextRun {
                            len: if code.fold_at(*row).is_some() {
                                "›".len()
                            } else {
                                "⌄".len()
                            },
                            font: gpui::font(crate::fonts::mono()),
                            color: crate::theme::content(0.45),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }],
                        None,
                    );
                    let _ = arrow_line.paint(
                        point(
                            state.text_bounds.left() - px(12.),
                            bounds.top() + px(*top) - state.scroll.y,
                        ),
                        lh,
                        TextAlign::Left,
                        None,
                        w,
                        cx,
                    );
                }
                let _ = shaped;
                let number: SharedString = (row + 1).to_string().into();
                let len = number.len();
                let line = w.text_system().shape_line(
                    number,
                    px(11.),
                    &[TextRun {
                        len,
                        font: gpui::font(crate::fonts::mono()),
                        color: crate::theme::content(0.3),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }],
                    None,
                );
                let _ = line.paint(
                    point(
                        state.text_bounds.left() - px(26.) - line.width,
                        bounds.top() + px(*top) - state.scroll.y,
                    ),
                    lh,
                    TextAlign::Left,
                    None,
                    w,
                    cx,
                );
            }
            // What git sees as changed, as a bar between the line numbers
            // and the fold arrows. The diff view shows it whole instead.
            if !code.diff {
                let x = state.text_bounds.left() - px(21.);
                for ((row, line), top) in state.lines.iter().zip(&tops) {
                    let y = bounds.top() + px(*top) - state.scroll.y;
                    for change in &code.analysis.changes {
                        let first = code.row(change.from);
                        let bar = if change.kind == "del" {
                            // Lines were removed just above this one.
                            (first == *row).then(|| {
                                Bounds::new(point(x - px(1.), y - px(2.)), size(px(6.), px(4.)))
                            })
                        } else {
                            let last = code.row(change.to.saturating_sub(1)).max(first);
                            (first..=last).contains(row).then(|| {
                                Bounds::new(point(x, y), size(px(3.), line.size(lh).height))
                            })
                        };
                        if let Some(bar) = bar {
                            w.paint_quad(
                                fill(bar, reading::change_color(&change.kind, cx))
                                    .corner_radii(px(1.)),
                            );
                        }
                    }
                }
            }
        });
        w.with_content_mask(
            Some(ContentMask {
                bounds: state.text_bounds,
            }),
            |w| {
                for (top, line, _) in &state.deleted {
                    let _ = line.paint(
                        point(
                            state.text_bounds.left() - state.scroll.x,
                            bounds.top() + px(*top) - state.scroll.y,
                        ),
                        lh,
                        TextAlign::Left,
                        None,
                        w,
                        cx,
                    );
                }
                for (((row, line), &start), top) in state.lines.iter().zip(&starts).zip(&tops) {
                    let y = bounds.top() + px(*top) - state.scroll.y;
                    let x = state.text_bounds.left() - state.scroll.x;
                    let row_end = code.source_end(*row, content_len);
                    if carets
                        .iter()
                        .any(|(_, cursor)| *cursor >= start && *cursor <= row_end)
                    {
                        w.paint_quad(fill(
                            Bounds::new(
                                point(state.text_bounds.left(), y),
                                size(state.text_bounds.size.width, line.size(lh).height),
                            ),
                            crate::theme::content(0.1),
                        ));
                    }
                    if let Some(decor) = &code.decor {
                        let first = decor.spans.partition_point(|s| s.range.end <= start);
                        for span in &decor.spans[first..] {
                            if span.range.start > row_end {
                                break;
                            }
                            paint_span(
                                code,
                                line,
                                *row,
                                span.range.clone(),
                                point(x, y),
                                lh,
                                span.color,
                                w,
                            );
                        }
                    }
                    // The matches are in order: the ones that end before
                    // this row are skipped at once, and the first that
                    // starts after it ends the row.
                    let first = code
                        .search_matches
                        .partition_point(|range| range.end <= start);
                    for range in &code.search_matches[first..] {
                        if range.start > row_end {
                            break;
                        }
                        let a = code.display_offset(*row, range.start).min(line.len());
                        let b = code.display_offset(*row, range.end).min(line.len());
                        if a < b {
                            let a = line_position(line, a, lh, false);
                            let b = line.position_for_index(b, lh).unwrap_or_default();
                            if a.y == b.y {
                                w.paint_quad(fill(
                                    Bounds::new(
                                        point(x + a.x, y + a.y),
                                        size((b.x - a.x).max(px(2.)), lh),
                                    ),
                                    rgb(0xe2c08d).opacity(0.46),
                                ));
                            }
                        }
                    }
                    let origin = point(x, y);
                    for range in state
                        .occurrences
                        .iter()
                        .filter(|range| range.start >= start && range.end <= row_end)
                    {
                        paint_span(
                            code,
                            line,
                            *row,
                            range.clone(),
                            origin,
                            lh,
                            crate::theme::accent_color().opacity(0.22),
                            w,
                        );
                    }
                    for at in state
                        .brackets
                        .iter()
                        .flat_map(|(open, close)| [*open, *close])
                        .filter(|at| *at >= start && *at < row_end)
                    {
                        paint_span(
                            code,
                            line,
                            *row,
                            at..at + 1,
                            origin,
                            lh,
                            crate::theme::content(0.22),
                            w,
                        );
                    }
                    for (selected, _) in &carets {
                        if selected.is_empty() || selected.end < start || selected.start > row_end {
                            continue;
                        }
                        let a = code.display_offset(*row, selected.start).min(line.len());
                        let b = code.display_offset(*row, selected.end).min(line.len());
                        if a < b
                            || (selected.start <= start + line.len()
                                && selected.end > start + line.len())
                        {
                            let a = line_position(line, a, lh, false);
                            let b = line.position_for_index(b, lh).unwrap_or_default();
                            let mut sy = a.y;
                            while sy <= b.y {
                                let left = if sy == a.y { a.x } else { px(0.) };
                                let right = if sy == b.y && selected.end <= start + line.len() {
                                    b.x
                                } else {
                                    state.text_bounds.size.width
                                };
                                w.paint_quad(fill(
                                    Bounds::new(
                                        point(x + left, y + sy),
                                        size((right - left).max(px(2.)), lh),
                                    ),
                                    crate::theme::text_selection(),
                                ));
                                sy += lh;
                            }
                        }
                    }
                    // A thin line down each level the row is indented past.
                    let levels = guides.get(painted_rows).copied().unwrap_or(0);
                    painted_rows += 1;
                    for level in 1..levels {
                        w.paint_quad(fill(
                            Bounds::new(
                                point(x + px(level as f32 * guide_step), y),
                                size(px(1.), line.size(lh).height),
                            ),
                            crate::theme::content(0.07),
                        ));
                    }
                    let _ = line.paint(point(x, y), lh, TextAlign::Left, None, w, cx);
                    // Where the next note after the line's text goes.
                    let mut end = line.position_for_index(line.len(), lh).unwrap_or_default();
                    if let Some(decor) = &code.decor {
                        if let Some(link) = &decor.link {
                            let a = code.display_offset(*row, link.start).min(line.len());
                            let b = code.display_offset(*row, link.end).min(line.len());
                            let from = line_position(line, a, lh, false);
                            let to = line.position_for_index(b, lh).unwrap_or_default();
                            if a < b && link.start >= start && from.y == to.y {
                                w.paint_quad(fill(
                                    Bounds::new(
                                        point(x + from.x, y + from.y + lh - px(3.)),
                                        size(to.x - from.x, px(1.)),
                                    ),
                                    crate::theme::accent_color(),
                                ));
                            }
                        }
                        if code.fold_at(*row).is_none() {
                            for note in decor.notes_on(*row) {
                                let text = plain_line(
                                    &note.text,
                                    None,
                                    11.,
                                    w,
                                    gutter::note_color(note.tone),
                                );
                                let _ = text.paint(
                                    point(x + end.x + px(14.), y + end.y),
                                    lh,
                                    TextAlign::Left,
                                    None,
                                    w,
                                    cx,
                                );
                                end.x += text.width() + px(14.);
                            }
                        }
                    }
                    for hint in code
                        .analysis
                        .hints
                        .iter()
                        .filter(|h| code.row(h.pos) == *row && code.fold_at(*row).is_none())
                    {
                        // After everything on the line, never at its own offset:
                        // text typed behind the statement would run into it.
                        let note = plain_line(
                            &hint.text,
                            None,
                            11.,
                            w,
                            if hint.ok {
                                Hsla::from(rgb(0x4ade80)).opacity(0.75)
                            } else {
                                Hsla::from(rgb(0xf87171)).opacity(0.9)
                            },
                        );
                        let _ = note.paint(
                            point(x + end.x + px(14.), y + end.y),
                            lh,
                            TextAlign::Left,
                            None,
                            w,
                            cx,
                        );
                        end.x += note.width() + px(14.);
                    }
                    for (selected, cursor) in &carets {
                        let cursor = *cursor;
                        // One caret draws only without a selection; several
                        // show where each of them is.
                        if focused
                            && (selected.is_empty() || carets.len() > 1)
                            && cursor >= start
                            && cursor <= row_end
                        {
                            let p = line_position(
                                line,
                                code.display_offset(*row, cursor),
                                lh,
                                code_affinity == Some((cursor, true)),
                            );
                            w.paint_quad(fill(
                                Bounds::new(point(x + p.x, y + p.y), size(px(1.5), lh)),
                                crate::theme::content(1.),
                            ));
                        }
                    }
                }
            },
        );
        let sticky = paint_sticky(bounds, state, lh, w, cx);
        self.input.update(cx, |i, _| {
            i.bounds = Some(state.text_bounds);
            i.scroll_x = state.scroll.x;
            i.scroll_y = state.scroll.y;
            let code = i.code.as_mut().unwrap();
            code.clear_reveal();
            code.rail = Some(rail);
            code.markers = markers;
            code.sticky = sticky;
            for (_, line) in &state.lines {
                code.max_width = code
                    .max_width
                    .max(line.width() - state.text_bounds.size.width + px(20.));
            }
            code.visible = std::mem::take(&mut state.lines);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, WindowBounds, WindowOptions};
    #[gpui::test]
    fn wrapped_editor_keeps_unicode_selection_visual_navigation_and_resize_in_sync(
        cx: &mut TestAppContext,
    ) {
        let window = cx.update(|cx| {
            bind(cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(400.), px(240.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| cx.new(Input::editor),
            )
            .unwrap()
        });
        let text = format!("{}🙂漢字\nsecond line\n", "word ".repeat(30));
        window
            .update(cx, |i, w, cx| {
                w.focus(&i.focus, cx);
                i.set_text(text.clone(), cx);
                i.move_to(0, cx);
            })
            .unwrap();
        cx.refresh().unwrap();
        let height = window
            .update(cx, |i, _, _| {
                let code = i.code.as_ref().unwrap();
                assert!(code.tops[1] - code.tops[0] > i.line_height * 2.);
                for (at, _) in text
                    .char_indices()
                    .take_while(|(at, _)| *at < text.find('\n').unwrap())
                {
                    assert_eq!(i.code_index(i.code_position(at)), at, "UTF-8 offset {at}");
                }
                code.total()
            })
            .unwrap();
        cx.simulate_keystrokes(window.into(), "down");
        window
            .update(cx, |i, _, _| {
                assert_eq!(
                    i.cursor_location().0,
                    1,
                    "Down moves within a wrapped logical line"
                );
                assert!(i.cursor() > 0);
                assert_eq!(
                    i.code_position(i.cursor()).y,
                    px(TOP_PADDING + i.line_height)
                );
            })
            .unwrap();
        cx.simulate_window_resize(window.into(), size(px(260.), px(240.)));
        cx.refresh().unwrap();
        window
            .update(cx, |i, _, cx| {
                assert!(i.code.as_ref().unwrap().total() > height);
                i.set_word_wrap(false, cx);
            })
            .unwrap();
        cx.refresh().unwrap();
        window
            .update(cx, |i, _, _| {
                assert_eq!(i.content.as_ref(), text);
                assert_eq!(
                    i.code.as_ref().unwrap().tops[1] - TOP_PADDING,
                    i.line_height
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn overview_markers_jump_and_the_thumb_drags_without_editing_or_selecting(
        cx: &mut TestAppContext,
    ) {
        use crate::editor_analysis::{Change, Diagnostic};
        let window = cx.update(|cx| {
            bind(cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(400.), px(240.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| cx.new(Input::editor),
            )
            .unwrap()
        });
        let text: String = (0..200).map(|n| format!("line {n}\n")).collect();
        let diagnostic = text.find("line 150").unwrap();
        let change = text.find("line 80").unwrap();
        window
            .update(cx, |i, w, cx| {
                w.focus(&i.focus, cx);
                i.set_text(text.clone(), cx);
                i.set_editor_analysis(
                    Analysis {
                        diagnostics: vec![Diagnostic {
                            from: diagnostic,
                            to: diagnostic + 4,
                            severity: "error".into(),
                            message: "Unexpected token".into(),
                        }],
                        changes: vec![Change {
                            kind: "mod".into(),
                            from: change,
                            to: change + 7,
                            deleted: 1,
                            original: "old line\n".into(),
                            old_line: 80,
                            tokens: Vec::new(),
                        }],
                        folds: Vec::new(),
                        tokens: Vec::new(),
                        hints: Vec::new(),
                    },
                    cx,
                );
            })
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        let (rail, error_tick, change_tick) = window
            .update(visual, |i, _, _| {
                let code = i.code.as_ref().unwrap();
                (
                    code.rail.unwrap(),
                    code.markers[0].bounds.center(),
                    code.markers[1].bounds.center(),
                )
            })
            .unwrap();
        assert_eq!(rail.size.width, px(18.));
        visual.simulate_click(error_tick, Default::default());
        visual.run_until_parked();
        window
            .update(visual, |i, _, _| {
                assert_eq!(i.cursor(), diagnostic);
                assert!(i.scroll_y > px(2000.));
                assert!(!i.selecting);
            })
            .unwrap();
        visual.simulate_click(change_tick, Default::default());
        visual.run_until_parked();
        let thumb = window
            .update(visual, |i, _, _| {
                assert_eq!(i.cursor(), diagnostic, "Git navigation preserves the caret");
                assert!(i.scroll_y < px(2000.));
                let code = i.code.as_ref().unwrap();
                let m = Metrics::new(
                    i.scroll_y.as_f32(),
                    code.total(),
                    rail.size.height.as_f32(),
                    rail.size.height.as_f32(),
                );
                // Grab the thumb away from the change tick, which deliberately
                // takes priority over dragging in the frontend.
                rail.origin + point(px(8.), px(m.thumb_top + 4.))
            })
            .unwrap();
        visual.simulate_mouse_down(thumb, MouseButton::Left, Default::default());
        let end = point(thumb.x, rail.bottom() - px(1.));
        visual.simulate_mouse_move(end, MouseButton::Left, Default::default());
        visual.simulate_mouse_up(end, MouseButton::Left, Default::default());
        visual.run_until_parked();
        window
            .update(visual, |i, _, _| {
                assert_eq!(i.content.as_ref(), text);
                assert_eq!(i.cursor(), diagnostic);
                assert!(i.scroll_y > px(3500.), "drag ended at {:?}", i.scroll_y);
                assert!(i.code.as_ref().unwrap().drag_offset.is_none());
                assert!(!i.selecting);
            })
            .unwrap();
    }
    #[gpui::test]
    fn drag_selection_keeps_scrolling_past_the_viewport_edge(cx: &mut TestAppContext) {
        let window = cx.update(|cx| {
            bind(cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(400.), px(240.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| cx.new(Input::editor),
            )
            .unwrap()
        });
        window
            .update(cx, |input, w, cx| {
                w.focus(&input.focus, cx);
                input.set_text((0..1_000).map(|n| format!("line {n}\n")).collect(), cx);
                input.move_to(0, cx);
            })
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        let bounds = window.update(visual, |i, _, _| i.bounds.unwrap()).unwrap();
        let start = bounds.origin + point(px(4.), px(10.));
        visual.simulate_mouse_down(start, MouseButton::Left, Default::default());
        let anchor = window.update(visual, |i, _, _| i.cursor()).unwrap();
        // Leave the editor and hold still: the selection must keep growing.
        let below = point(start.x, bounds.bottom() + px(40.));
        visual.simulate_mouse_move(below, MouseButton::Left, Default::default());
        visual
            .executor()
            .advance_clock(std::time::Duration::from_millis(500));
        visual.run_until_parked();
        let (scrolled, row) = window
            .update(visual, |i, _, _| {
                assert!(i.autoscroll.is_some());
                (i.scroll_y, i.code.as_ref().unwrap().row(i.selection.end))
            })
            .unwrap();
        assert!(scrolled > bounds.size.height, "scrolled {scrolled:?}");
        assert!(row > 20, "selected to row {row}");
        visual.simulate_mouse_up(below, MouseButton::Left, Default::default());
        visual.run_until_parked();
        window
            .update(visual, |i, _, _| {
                assert!(!i.selecting);
                assert!(i.autoscroll.is_none());
                assert_eq!(i.selection.start, anchor);
                assert_eq!(i.scroll_y, scrolled);
            })
            .unwrap();
    }
    #[gpui::test]
    fn editor_keyboard_undo_ime_and_viewport_are_native_and_bounded(cx: &mut TestAppContext) {
        let window = cx.update(|cx| {
            bind(cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(400.), px(240.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| cx.new(Input::editor),
            )
            .unwrap()
        });
        window
            .update(cx, |input, w, cx| {
                w.focus(&input.focus, cx);
                input.set_text((0..10_000).map(|n| format!("line {n}: 🙂\n")).collect(), cx);
                input.move_to(0, cx);
                input.reset_editor_history();
            })
            .unwrap();
        cx.refresh().unwrap();
        window
            .update(cx, |input, _, _| {
                assert!(input.code.as_ref().unwrap().visible.len() < 20);
                assert_eq!(input.cursor_location(), (1, 1));
            })
            .unwrap();
        let m = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        cx.simulate_keystrokes(window.into(), "tab enter");
        window
            // The tab's whitespace moves down with the text it leads.
            .update(cx, |i, _, _| assert!(i.content.starts_with("\n    line 0")))
            .unwrap();
        cx.simulate_keystrokes(window.into(), &format!("{m}-z {m}-z"));
        window
            .update(cx, |i, _, _| assert!(i.content.starts_with("line 0")))
            .unwrap();
        cx.simulate_keystrokes(window.into(), &format!("{m}-shift-z"));
        window
            .update(cx, |i, w, cx| {
                assert!(i.content.starts_with("    line 0"));
                i.replace_and_mark_text_in_range(None, "漢", None, w, cx);
                i.replace_text_in_range(None, "漢字", w, cx);
                assert!(i.content.starts_with("    漢字line"));
                i.undo(&Undo, w, cx);
                assert!(i.content.starts_with("    line"));
                i.move_to(i.content.len(), cx);
            })
            .unwrap();
        cx.refresh().unwrap();
        window
            .update(cx, |i, _, cx| {
                assert!(i.scroll_y > px(100_000.));
                let code = i.code.as_mut().unwrap();
                assert!(code.visible.len() < 20);
                i.scroll_y = px(0.);
                code.reveal = false;
                cx.notify();
            })
            .unwrap();
        cx.refresh().unwrap();
        window
            .update(cx, |i, w, cx| {
                assert_eq!(
                    i.scroll_y,
                    px(0.),
                    "scrolling away must not snap back to the caret"
                );
                i.move_to(0, cx);
                let before = i.content.clone();
                i.replace_text_in_range(None, &"x".repeat(document_limit()), w, cx);
                assert_eq!(
                    i.content, before,
                    "oversized edits must be rejected in full"
                );
            })
            .unwrap();
    }
    fn document_limit() -> usize {
        socode_core::files::document::MAX_LINE_BYTES + 1
    }
}

#[cfg(test)]
mod feature_tests {
    use super::*;
    use gpui::{TestAppContext, WindowBounds, WindowOptions};
    fn editor(cx: &mut TestAppContext) -> gpui::WindowHandle<Input> {
        cx.update(|cx| {
            bind(cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(500.), px(300.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| cx.new(Input::editor),
            )
            .unwrap()
        })
    }
    #[gpui::test]
    fn folds_keep_source_offsets_and_expand_when_search_reveals_hidden_text(
        cx: &mut TestAppContext,
    ) {
        let window = editor(cx);
        let source = "function hello() {\n  const emoji = '🙂';\n  return emoji;\n}\n";
        window
            .update(cx, |i, _, cx| {
                i.set_text(source.into(), cx);
                i.set_editor_analysis(
                    crate::editor_analysis::analyze("a.js", source, None).unwrap(),
                    cx,
                );
                i.toggle_fold_row(0, cx);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |i, _, cx| {
                let code = i.code.as_ref().unwrap();
                let fold = code.folded[0].clone();
                assert_eq!(i.content.as_ref(), source);
                assert!(code.hidden(1) && code.hidden(2) && code.hidden(3));
                assert_eq!(i.next(fold.from), fold.to);
                let p = i.code_position(fold.to);
                assert_eq!(i.code_index(p), fold.to);
                i.replace_bytes(0..0, "// header\n", 10, cx);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |i, _, cx| {
                assert_eq!(
                    i.code.as_ref().unwrap().folded.len(),
                    1,
                    "editing before a fold keeps it collapsed"
                );
                let at = i.content.find("emoji").unwrap();
                i.select_range(at..at + 5, cx);
                assert!(i.code.as_ref().unwrap().folded.is_empty());
            })
            .unwrap();
    }
    #[gpui::test]
    fn toggle_comment_takes_the_selected_lines_or_the_carets_and_undoes_in_one_step(
        cx: &mut TestAppContext,
    ) {
        let window = editor(cx);
        window
            .update(cx, |i, w, cx| {
                i.set_editor_path("a.py".into());
                i.set_text("def f():\n    a = 1\n    b = 2\nend".into(), cx);
                // From inside line 2 to inside line 3: both whole lines.
                i.select_range(13..24, cx);
                i.toggle_comment(&ToggleComment, w, cx);
                assert_eq!(
                    i.content.as_ref(),
                    "def f():\n    # a = 1\n    # b = 2\nend"
                );
                assert_eq!(i.selection, 9..32);
                i.toggle_comment(&ToggleComment, w, cx);
                assert_eq!(i.content.as_ref(), "def f():\n    a = 1\n    b = 2\nend");
                i.undo(&Undo, w, cx);
                assert_eq!(
                    i.content.as_ref(),
                    "def f():\n    # a = 1\n    # b = 2\nend"
                );
                // No selection: the caret's line, and the caret stays in its text.
                i.set_text("x = 1\ny = 2".into(), cx);
                i.select_range(9..9, cx);
                i.toggle_comment(&ToggleComment, w, cx);
                assert_eq!(i.content.as_ref(), "x = 1\n# y = 2");
                assert_eq!(i.selection, 11..11);
                // A file whose format has no comments is left alone.
                i.set_editor_path("a.json".into());
                i.set_text("{}".into(), cx);
                assert!(i.comment_syntax().is_none());
            })
            .unwrap();
    }
    #[gpui::test]
    fn autocomplete_accepts_with_tab_and_deleted_diff_rows_remain_outside_the_document(
        cx: &mut TestAppContext,
    ) {
        let window = editor(cx);
        window
            .update(cx, |i, _, cx| {
                i.set_editor_path("a.ts".into());
                i.set_text("cons".into(), cx);
                i.schedule_completion(true, cx);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |i, w, cx| {
                let code = i.code.as_mut().unwrap();
                code.completion_index = code
                    .completions
                    .iter()
                    .position(|c| c.label == "const")
                    .unwrap();
                i.indent(&Indent, w, cx);
                assert_eq!(i.content.as_ref(), "const");
                i.undo(&Undo, w, cx);
                assert_eq!(i.content.as_ref(), "cons");
                i.set_text("const value = 2;\n".into(), cx);
                i.set_editor_diff(true, true);
                let analysis =
                    crate::editor_analysis::analyze("a.ts", &i.content, Some("const value = 1;\n"))
                        .unwrap();
                i.set_editor_analysis(analysis, cx);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |i, _, _| {
                let code = i.code.as_ref().unwrap();
                assert_eq!(code.deleted_rows.len(), 1);
                assert_eq!(code.deleted_rows[0].2, "const value = 1;");
                assert_eq!(code.tops[0], TOP_PADDING + i.line_height);
                assert_eq!(i.content.as_ref(), "const value = 2;\n");
            })
            .unwrap();
    }
    #[gpui::test]
    fn reveal_change_survives_an_analysis_update_before_paint(cx: &mut TestAppContext) {
        let window = editor(cx);
        let original: String = (0..300)
            .map(|n| format!("const line_{n} = {n};\n"))
            .collect();
        let current = original.replace("const line_200 = 200;", "const line_200 = 2000;");
        let shifted_baseline = original.replace("const line_10 = 10;", "const line_10 = 100;");
        let initial = crate::editor_analysis::analyze("a.js", &current, Some(&original)).unwrap();
        let shifted =
            crate::editor_analysis::analyze("a.js", &current, Some(&shifted_baseline)).unwrap();
        let clean = crate::editor_analysis::analyze("a.js", &current, Some(&current)).unwrap();
        assert_eq!(initial.changes.len(), 1);
        assert_eq!(shifted.changes.len(), 2);
        assert_eq!(initial.changes[0].from, shifted.changes[1].from);
        assert!(clean.changes.is_empty());

        window
            .update(cx, |i, _, cx| {
                i.set_editor_path("a.js".into());
                i.set_editor_diff(true, true);
                i.set_text(current.clone(), cx);
                i.select_range(0..0, cx);
                i.set_editor_analysis(initial.clone(), cx);
            })
            .unwrap();
        cx.refresh().unwrap();

        // A new analysis arrives between reveal_change and the next paint while
        // the caret is still at the start of a change, now at a different index.
        window
            .update(cx, |i, _, cx| {
                assert_eq!(i.scroll_y, px(0.));
                i.reveal_change(0, cx);
                i.set_editor_analysis(shifted.clone(), cx);
            })
            .unwrap();
        cx.refresh().unwrap();
        window
            .update(cx, |i, _, _| {
                let code = i.code.as_ref().unwrap();
                let span = code.change_spans[1];
                let expected = span.top - 4. * i.line_height;
                assert!(
                    (i.scroll_y.as_f32() - expected).abs() <= 1.,
                    "expected change reveal with context near {expected}, got {}",
                    i.scroll_y.as_f32()
                );
            })
            .unwrap();

        // When the new analysis no longer has a change at the caret, fall back
        // to revealing the caret row instead of dropping the scroll.
        window
            .update(cx, |i, _, cx| {
                i.set_editor_analysis(initial.clone(), cx);
                i.scroll_y = px(0.);
                i.code.as_mut().unwrap().clear_reveal();
                cx.notify();
            })
            .unwrap();
        cx.refresh().unwrap();
        window
            .update(cx, |i, _, cx| {
                assert_eq!(i.scroll_y, px(0.));
                i.reveal_change(0, cx);
                i.set_editor_analysis(clean, cx);
            })
            .unwrap();
        cx.refresh().unwrap();
        window
            .update(cx, |i, _, _| {
                let code = i.code.as_ref().unwrap();
                let row_top = code.top(code.row(i.cursor()), i.line_height);
                let top = i.scroll_y.as_f32();
                let height = i.bounds.unwrap().size.height.as_f32();
                assert!(
                    row_top >= top && row_top + i.line_height <= top + height,
                    "expected caret row at {row_top} inside [{top}, {}]",
                    top + height
                );
            })
            .unwrap();

        // When no reveal was pending, an analysis update must not scroll.
        window
            .update(cx, |i, _, cx| {
                i.scroll_y = px(0.);
                i.code.as_mut().unwrap().clear_reveal();
                cx.notify();
            })
            .unwrap();
        cx.refresh().unwrap();
        window
            .update(cx, |i, _, cx| {
                assert_eq!(i.scroll_y, px(0.));
                i.set_editor_analysis(initial, cx);
            })
            .unwrap();
        cx.refresh().unwrap();
        window
            .update(cx, |i, _, _| {
                assert_eq!(i.scroll_y, px(0.));
            })
            .unwrap();
    }
}
