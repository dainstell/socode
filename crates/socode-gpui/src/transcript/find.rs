//! Find in the conversation: a bar over the transcript that marks every
//! match, steps through them and opens whatever folds a match away.
//!
//! The matches come from the source rows, read as the transcript would draw
//! them unfolded, so a match inside folded work, a closed tool group, a
//! collapsed thought or a clamped prompt counts and can be stepped to.
use super::*;
use crate::input::{self, Input};
use crate::markdown::{Matcher, SearchMark, Target};
use crate::right_panel::icon_action;
use gpui::{AnyElement, App, FocusHandle, Focusable, KeyBinding, Subscription, Task, actions};
use socode_core::search::MatchOptions;
use std::time::Duration;

actions!(
    transcript,
    [
        Find,
        FindNext,
        FindPrevious,
        DismissFind,
        MatchCase,
        WholeWord,
        UseRegex
    ]
);

const FIND_CONTEXT: &str = "TranscriptFind";
/// How long a running turn's new rows wait before they are searched.
const REINDEX_DELAY: Duration = Duration::from_millis(200);
/// The bar's distance from the pane's edges.
const BAR_INSET: f32 = 20.;
/// The band at the viewport's top that the bar and the edge fade cover.
const TOP_GUARD: f32 = 56.;
/// The band at its bottom that the jump button and the composer's fade cover.
const BOTTOM_GUARD: f32 = 72.;

pub(crate) fn bind(cx: &mut App) {
    let m = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    // On the session, so the composer and the transcript both open it.
    let session = Some("Session");
    cx.bind_keys([
        KeyBinding::new(&format!("{m}-f"), Find, session),
        KeyBinding::new(&format!("{m}-g"), FindNext, session),
        KeyBinding::new(&format!("{m}-shift-g"), FindPrevious, session),
        KeyBinding::new("f3", FindNext, session),
        KeyBinding::new("shift-f3", FindPrevious, session),
        KeyBinding::new("escape", DismissFind, Some(FIND_CONTEXT)),
        // The find field is a Composer, whose Shift+Enter would add a newline.
        KeyBinding::new(
            "shift-enter",
            FindPrevious,
            Some("TranscriptFind > Composer"),
        ),
        KeyBinding::new("alt-c", MatchCase, Some(FIND_CONTEXT)),
        KeyBinding::new("alt-w", WholeWord, Some(FIND_CONTEXT)),
        KeyBinding::new("alt-r", UseRegex, Some(FIND_CONTEXT)),
    ]);
}

/// Where a match is: its message, the row of that message, the text of that
/// row and the byte in it. Matches of any query order alike by it.
type Pos = (usize, usize, usize, usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A message drawn as plain text: a prompt, or a notice inside a turn.
    Plain {
        prompt: bool,
    },
    Prose,
    Thought,
    /// A tool call, matched by its caption and marked as a whole row.
    Tool,
    Note,
}
/// One message's searchable text.
struct Entry {
    start: usize,
    kind: Kind,
    /// The tool group that folds it, by the group's first row.
    phase: Option<usize>,
    /// One per row the message draws, each holding the texts that row marks
    /// on their own.
    pieces: Vec<Vec<String>>,
    matches: usize,
}
#[derive(Clone, Copy)]
struct Hit {
    start: usize,
    /// Its place among the message's matches.
    nth: usize,
    at: (usize, usize, usize),
}
impl Hit {
    fn pos(&self) -> Pos {
        (self.start, self.at.0, self.at.1, self.at.2)
    }
}
/// The drawn row that holds the current match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Located {
    ix: usize,
    key: (usize, usize),
    /// The match's place in the row; `None` marks the whole row.
    index: Option<usize>,
}

pub(super) struct FindBar {
    field: Entity<Input>,
    open: bool,
    options: MatchOptions,
    invalid: bool,
    matcher: Option<Matcher>,
    index: Vec<Entry>,
    /// The first row that changed since the index was built.
    stale_from: Option<usize>,
    hits: Vec<Hit>,
    current: Option<usize>,
    /// Where the next query starts looking: the current match, or the top of
    /// the viewport when the bar opened.
    anchor: Pos,
    located: Option<Located>,
    /// The current match is above the displayed rows, which are loading.
    awaiting_history: bool,
    /// The current match was scrolled to and its row is not measured yet.
    settle: bool,
    restore_focus: Option<FocusHandle>,
    reindex: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

fn markdown_pieces(text: &str) -> Vec<Vec<String>> {
    let mut parser = MarkdownParser::new();
    parser.set_text(text);
    parser.finish_display();
    parser
        .tree()
        .blocks
        .iter()
        .flat_map(|block| markdown::rows(&block.block))
        .map(|row| markdown::search_segments(&row))
        .collect()
}

/// Counts every entry's matches and lists them in reading order.
fn collect_hits(index: &mut [Entry], matcher: Option<&Matcher>) -> Vec<Hit> {
    let mut hits = Vec::new();
    for entry in index {
        entry.matches = 0;
        let Some(matcher) = matcher else { continue };
        for (piece, segments) in entry.pieces.iter().enumerate() {
            for (segment, text) in segments.iter().enumerate() {
                if entry.kind == Kind::Tool {
                    // A caption is not drawn as one text; its row is the match.
                    if entry.matches == 0 && matcher.is_match(text) {
                        hits.push(Hit {
                            start: entry.start,
                            nth: 0,
                            at: (piece, segment, 0),
                        });
                        entry.matches = 1;
                    }
                    continue;
                }
                for range in matcher.ranges(text) {
                    hits.push(Hit {
                        start: entry.start,
                        nth: entry.matches,
                        at: (piece, segment, range.start),
                    });
                    entry.matches += 1;
                }
            }
        }
    }
    hits
}

impl TranscriptView {
    /// The text chunks a plain message draws, one per row.
    pub(super) fn plain_chunks(
        &self,
        at: usize,
        end: usize,
        display: Option<String>,
    ) -> Vec<String> {
        if let Some(text) = display {
            let mut transcript = socode_core::transcript::Transcript::default();
            transcript.begin("user");
            transcript.append(&text);
            transcript.rows.into_iter().map(|row| row.text).collect()
        } else {
            self.source[at..end]
                .iter()
                .filter(|r| r.role != "mono-system")
                .map(|row| row.text.clone())
                .collect()
        }
    }
    /// What a tool call's row says: its action and target, and the model's
    /// own description of a command.
    fn tool_caption(&self, call: &ToolCall) -> String {
        if call.is_milestone() {
            return call.summary().0;
        }
        let shown = call.presentation_in(self.file_link_base.as_deref());
        let mut caption = String::new();
        if shown.action != "Run" {
            caption.push_str(&shown.action);
            caption.push(' ');
        }
        caption.push_str(&shown.target);
        if let Some(description) = &shown.description {
            caption.push('\n');
            caption.push_str(description);
        }
        caption
    }
    /// The start of the turn that holds `row`: a tool group never crosses it,
    /// so the index can be rebuilt from there.
    fn find_reindex_start(&self, row: usize) -> usize {
        let row = row.min(self.source.len());
        let mut from = self.source[..row]
            .iter()
            .rposition(Row::is_prompt)
            .map_or(0, |prompt| prompt + 1);
        while from > 0 && self.source.get(from).is_some_and(|row| !row.first) {
            from -= 1;
        }
        from
    }
    /// What a find can reach in the messages from `from` on, as they would be
    /// drawn with everything unfolded.
    fn find_entries(&self, from: usize) -> Vec<Entry> {
        let phases = if self.mono {
            phases::Phases::default()
        } else {
            phases::collect(&self.source, from, self.streaming)
        };
        // How many of each group's calls earlier messages took.
        let mut taken: HashMap<usize, usize> = HashMap::new();
        let mut entries = Vec::new();
        let mut at = from;
        while at < self.source.len() {
            let end = (at + 1..self.source.len())
                .find(|&i| self.source[i].first)
                .unwrap_or(self.source.len());
            let role = self.source[at].role.as_str();
            let text: String = self.source[at..end]
                .iter()
                .map(|r| r.text.as_str())
                .collect();
            let group = phases.at(at);
            let call = if role != "tool" {
                None
            } else if let Some(group) = group {
                let next = taken.entry(group.start).or_default();
                *next += 1;
                group.calls.get(*next - 1).cloned()
            } else {
                serde_json::from_str::<ToolCall>(&text).ok()
            };
            // Rows the transcript never draws, in any fold state.
            let undrawn = phases.hidden.contains(&at)
                || (role == "error" && text.trim() == "Stopped")
                || matches!(
                    role,
                    "visual"
                        | "mono-card"
                        | "mono-note"
                        | "mono-document"
                        | "mono-launch"
                        | socode_core::transcript::attachments::ROLE
                )
                || (self.mono
                    && (matches!(role, "tool" | "reasoning")
                        || (role == "assistant"
                            && (text.trim().starts_with("<reaction>")
                                || self.mono_prose_hidden(at)))));
            let (kind, pieces) = if undrawn {
                (Kind::Prose, Vec::new())
            } else if role == "interjection" {
                let note =
                    serde_json::from_str::<socode_core::transcript::Interjection>(&text).ok();
                (
                    Kind::Note,
                    note.map(|note| vec![vec![note.text]]).unwrap_or_default(),
                )
            } else if let Some(call) = call {
                (Kind::Tool, vec![vec![self.tool_caption(&call)]])
            } else if role == "assistant" {
                (Kind::Prose, markdown_pieces(&text))
            } else if role == "reasoning" {
                (Kind::Thought, markdown_pieces(&text))
            } else {
                let display = if role == "user" {
                    attachments::message(&self.source, end, &text).0
                } else {
                    None
                };
                (
                    Kind::Plain {
                        prompt: self.source[at].is_prompt(),
                    },
                    self.plain_chunks(at, end, display)
                        .into_iter()
                        .map(|chunk| vec![chunk])
                        .collect(),
                )
            };
            if pieces.iter().any(|piece| !piece.is_empty()) {
                entries.push(Entry {
                    start: at,
                    kind,
                    phase: group.map(|group| group.start),
                    pieces,
                    matches: 0,
                });
            }
            at = end;
        }
        entries
    }
    /// The message at the top of the viewport, where a new find starts.
    fn find_viewport_pos(&self) -> Pos {
        let top = self.list.logical_scroll_top().item_ix;
        let start = self
            .rows
            .get(top)
            .or(self.rows.last())
            .map_or(0, |row| row.key.0);
        (start, 0, 0, 0)
    }
    fn find_field(&self) -> Option<Entity<Input>> {
        self.find.as_ref().map(|find| find.field.clone())
    }
    /// Whether the bar is open, for the session's key handling.
    pub(crate) fn find_open(&self) -> bool {
        self.find.as_ref().is_some_and(|find| find.open)
    }

    /// Cmd+F: opens the bar, or selects its text when it is open. Selected
    /// transcript text becomes the query.
    pub(crate) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A subagent's view and a suspended transcript draw no rows to find in.
        if self.subagent_focus.id.is_some()
            || self.history_position.is_some()
            || self.source.is_empty()
        {
            return;
        }
        if self.find.is_none() {
            let field = cx.new(|cx| {
                let mut field = Input::field("Find in conversation", "Find", content(0.35), cx);
                field.set_font_size(12.);
                field
            });
            let subscriptions = vec![
                cx.subscribe(&field, |this, _, _: &input::Changed, cx| {
                    this.refresh_find(true, cx)
                }),
                cx.subscribe_in(
                    &field,
                    window,
                    |this, _, _: &input::Submitted, window, cx| this.step_find(false, window, cx),
                ),
            ];
            self.find = Some(FindBar {
                field,
                open: false,
                options: MatchOptions::default(),
                invalid: false,
                matcher: None,
                index: Vec::new(),
                stale_from: Some(0),
                hits: Vec::new(),
                current: None,
                anchor: (0, 0, 0, 0),
                located: None,
                awaiting_history: false,
                settle: false,
                restore_focus: None,
                reindex: None,
                _subscriptions: subscriptions,
            });
        }
        let selected = self
            .selected_text()
            .filter(|text| !text.contains('\n') && text.len() <= 200);
        let anchor = self.find_viewport_pos();
        let Some(find) = self.find.as_mut() else {
            return;
        };
        let field = find.field.clone();
        let reopened = !find.open;
        if reopened {
            find.open = true;
            find.anchor = anchor;
            find.stale_from = Some(0);
            find.restore_focus = window.focused(cx);
        }
        if let Some(text) = selected {
            field.update(cx, |field, cx| field.set_text(text, cx));
        }
        field.update(cx, |field, cx| {
            let len = field.content.len();
            field.select_range(0..len, cx);
        });
        window.focus(&field.focus_handle(cx), cx);
        if reopened {
            // The whole conversation is searched, not only the loaded pages.
            if self.history_before.is_some() && !self.history_loading {
                self.load_older_page(true, cx);
            }
            self.refresh_find(true, cx);
        }
        cx.notify();
    }
    /// Esc: closes the bar, clears every mark and gives the keyboard back.
    pub(crate) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut().filter(|find| find.open) else {
            return;
        };
        // Back to where the keyboard was, or to the transcript itself.
        let focus = find.restore_focus.take().or(self.selection_focus.clone());
        self.forget_find();
        // A saved search hit's marks go with the bar's.
        self.search_match = None;
        if let Some(focus) = focus {
            window.focus(&focus, cx);
        }
        cx.notify();
    }
    /// Closes the bar and frees its index; the query stays for the next find.
    pub(super) fn forget_find(&mut self) {
        if let Some(find) = &mut self.find {
            find.open = false;
            find.matcher = None;
            find.invalid = false;
            find.index = Vec::new();
            find.stale_from = Some(0);
            find.hits = Vec::new();
            find.current = None;
            find.located = None;
            find.awaiting_history = false;
            find.settle = false;
            find.reindex = None;
        }
    }
    /// Enter, Cmd+G and their Shift forms: the next or previous match,
    /// wrapping at either end.
    pub(crate) fn step_find(
        &mut self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.find_open() {
            self.open_find(window, cx);
            return;
        }
        let Some(find) = &mut self.find else { return };
        if find.hits.is_empty() {
            return;
        }
        let count = find.hits.len() as isize;
        let next = match find.current {
            Some(current) => current as isize + if backwards { -1 } else { 1 },
            None => 0,
        };
        let next = next.rem_euclid(count) as usize;
        find.current = Some(next);
        find.anchor = find.hits[next].pos();
        self.reveal_find(true, cx);
    }
    fn toggle_find_option(
        &mut self,
        toggle: impl FnOnce(&mut MatchOptions),
        cx: &mut Context<Self>,
    ) {
        if let Some(find) = &mut self.find {
            toggle(&mut find.options);
            self.refresh_find(true, cx);
        }
    }

    /// Rows from `from` on changed. A running turn's rows are searched after
    /// a pause, so a stream of patches does not re-read the turn each time.
    pub(super) fn find_source_changed(&mut self, from: usize, cx: &mut Context<Self>) {
        let streaming = self.streaming;
        let Some(find) = self.find.as_mut().filter(|find| find.open) else {
            return;
        };
        find.stale_from = Some(find.stale_from.map_or(from, |stale| stale.min(from)));
        if !streaming {
            find.reindex = None;
            self.refresh_find(false, cx);
        } else if find.reindex.is_none() {
            find.reindex = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(REINDEX_DELAY).await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(find) = &mut this.find {
                        find.reindex = None;
                    }
                    this.refresh_find(false, cx);
                });
            }));
        }
    }
    /// Every source row was renumbered: the index is rebuilt from the top.
    pub(super) fn find_shifted(&mut self, f: &dyn Fn(usize) -> Option<usize>) {
        if let Some(find) = &mut self.find {
            find.index = Vec::new();
            find.stale_from = Some(0);
            find.hits = Vec::new();
            find.current = None;
            find.located = None;
            find.anchor.0 = f(find.anchor.0).unwrap_or(0);
        }
    }
    /// The row a pending match waits for, so history loads as far as it.
    pub(super) fn find_awaited_row(&self) -> Option<usize> {
        let find = self.find.as_ref().filter(|find| find.awaiting_history)?;
        find.current
            .and_then(|current| find.hits.get(current))
            .map(|hit| hit.start)
    }
    /// Older rows are displayed now: go to the match that waited for them.
    pub(super) fn find_history_loaded(&mut self, cx: &mut Context<Self>) {
        if let Some(find) = &mut self.find
            && std::mem::take(&mut find.awaiting_history)
        {
            self.reveal_find(true, cx);
        }
    }
    /// The drawn rows changed: find the current match among them again.
    pub(super) fn find_rows_changed(&mut self) {
        let Some(find) = self.find.as_ref().filter(|find| find.open) else {
            return;
        };
        let hit = find.current.and_then(|current| find.hits.get(current));
        let located = hit.and_then(|hit| self.find_locate(hit));
        if let Some(find) = &mut self.find {
            find.located = located;
        }
    }

    /// Reads the query again, over whatever rows changed, and keeps the
    /// reader on the match they were on, or the first one after it.
    fn refresh_find(&mut self, scroll: bool, cx: &mut Context<Self>) {
        let Some(mut find) = self.find.take() else {
            return;
        };
        if !find.open {
            self.find = Some(find);
            return;
        }
        if let Some(stale) = find.stale_from.take() {
            let from = self.find_reindex_start(stale);
            let keep = find.index.partition_point(|entry| entry.start < from);
            find.index.truncate(keep);
            find.index.extend(self.find_entries(from));
        }
        let query = find.field.read(cx).content.to_string();
        match Matcher::new(&query, find.options) {
            Ok(matcher) => {
                find.matcher = matcher;
                find.invalid = false;
            }
            Err(_) => {
                find.matcher = None;
                find.invalid = true;
            }
        }
        find.hits = collect_hits(&mut find.index, find.matcher.as_ref());
        // The first match at or after where the reader was, else the last
        // one before it.
        let after = find.hits.partition_point(|hit| hit.pos() < find.anchor);
        find.current = if find.hits.is_empty() {
            None
        } else {
            Some(after.min(find.hits.len() - 1))
        };
        if let Some(current) = find.current {
            find.anchor = find.hits[current].pos();
        }
        self.find = Some(find);
        self.reveal_find(scroll, cx);
    }
    /// How many matches a drawn row marks.
    fn find_row_matches(&self, row: &UiRow, matcher: &Matcher) -> usize {
        match &row.body {
            Body::Markdown(md) => markdown::search_segments(md)
                .iter()
                .map(|text| matcher.count(text))
                .sum(),
            Body::Plain(text) => matcher.count(text),
            Body::Interjection(note) => matcher.count(&note.text),
            _ => 0,
        }
    }
    /// The drawn row that holds `hit`, if nothing folds it away.
    fn find_locate(&self, hit: &Hit) -> Option<Located> {
        let find = self.find.as_ref()?;
        let matcher = find.matcher.as_ref()?;
        let entry = find
            .index
            .binary_search_by_key(&hit.start, |entry| entry.start)
            .ok()
            .map(|at| &find.index[at])?;
        let mut passed = 0;
        for (ix, row) in self.rows.iter().enumerate() {
            if row.key.0 != hit.start {
                continue;
            }
            if entry.kind == Kind::Tool {
                if matches!(row.body, Body::Tool { .. }) {
                    return Some(Located {
                        ix,
                        key: row.key,
                        index: None,
                    });
                }
                continue;
            }
            let matches = self.find_row_matches(row, matcher);
            if hit.nth < passed + matches {
                return Some(Located {
                    ix,
                    key: row.key,
                    index: Some(hit.nth - passed),
                });
            }
            passed += matches;
        }
        None
    }
    /// Opens what keeps `hit` from being drawn. Returns the row to rebuild
    /// from when anything changed.
    fn find_unfold(&mut self, hit: &Hit, drawn: bool) -> Option<usize> {
        let find = self.find.as_ref()?;
        let entry = find
            .index
            .binary_search_by_key(&hit.start, |entry| entry.start)
            .ok()
            .map(|at| &find.index[at])?;
        let (start, kind, phase) = (entry.start, entry.kind, entry.phase);
        let turn = self
            .messages
            .binary_search_by_key(&start, |message| message.start)
            .ok()
            .map(|at| self.messages[at].turn);
        let mut from = None;
        let mut changed = |row: usize| from = Some(from.map_or(row, |from: usize| from.min(row)));
        let opened = match kind {
            // A collapsed prompt draws its first four lines only.
            Kind::Plain { prompt: true } => self.expanded_prompts.insert(start),
            // A long note is cut short until it is opened.
            Kind::Note | Kind::Thought => self.expanded.insert(start),
            _ => false,
        };
        if opened {
            changed(start);
        }
        if !drawn && !matches!(kind, Kind::Plain { prompt: true }) && !self.mono {
            if let Some(turn) = turn
                && self.fold_work
                && self.work_folds.insert(turn, true) != Some(true)
            {
                changed(turn);
            }
            if let Some(group) = phase
                && self.phases.insert(group, true) != Some(true)
            {
                changed(turn.unwrap_or(group).min(group));
            }
        }
        from
    }
    /// How far below its row's top a match is drawn, as far as that is known
    /// without the text's layout.
    fn find_match_depth(&self, located: &Located, height: Pixels) -> Pixels {
        let (Some(index), Some(row)) = (located.index, self.rows.get(located.ix)) else {
            return px(0.);
        };
        let Some(matcher) = self.find.as_ref().and_then(|find| find.matcher.as_ref()) else {
            return px(0.);
        };
        let segments = match &row.body {
            Body::Markdown(md) => markdown::search_segments(md),
            Body::Plain(text) => vec![text.to_string()],
            Body::Interjection(note) => vec![note.text.clone()],
            _ => return px(0.),
        };
        let code_top = match &row.body {
            Body::Markdown(md) => match &md.part {
                Part::Code { lines, .. } => Some(if lines.start == 0 { 10. } else { 0. }),
                _ => None,
            },
            _ => None,
        };
        let total: usize = segments.iter().map(String::len).sum();
        let mut passed = 0;
        let mut before = 0;
        for (line, text) in segments.iter().enumerate() {
            let ranges = matcher.ranges(text);
            if let Some(range) = ranges.get(index - passed) {
                return if let Some(top) = code_top {
                    // Code lines are 20px each; only the first part has top padding.
                    px(top + line as f32 * 20.)
                } else {
                    height * ((before + range.start) as f32 / total.max(1) as f32)
                };
            }
            passed += ranges.len();
            before += text.len();
        }
        px(0.)
    }
    /// Whether the current match is drawn clear of the bar and the composer.
    /// `None` when its row has not been measured.
    fn find_match_offset(&self, located: &Located) -> Option<(Pixels, bool)> {
        let bounds = self.list.bounds_for_item(located.ix)?;
        let viewport = self.list.viewport_bounds();
        let y = bounds.top() + self.find_match_depth(located, bounds.size.height);
        let clear =
            y >= viewport.top() + px(TOP_GUARD) && y <= viewport.bottom() - px(BOTTOM_GUARD);
        Some((y - viewport.top(), clear))
    }
    /// Marks the current match and, with `scroll`, opens its folds and
    /// brings it into view.
    fn reveal_find(&mut self, scroll: bool, cx: &mut Context<Self>) {
        cx.notify();
        let Some(find) = &mut self.find else { return };
        find.located = None;
        let Some(hit) = find
            .current
            .and_then(|current| find.hits.get(current))
            .copied()
        else {
            return;
        };
        if hit.start < self.history_start {
            // Above the displayed rows: draw as far up as the match first.
            if scroll {
                find.awaiting_history = true;
                self.list.pause_following_tail();
                self.load_older_history(cx);
            }
            return;
        }
        let mut located = self.find_locate(&hit);
        if scroll && let Some(from) = self.find_unfold(&hit, located.is_some()) {
            self.list.pause_following_tail();
            self.rebuild(from, cx);
            located = self.find_locate(&hit);
        }
        if let Some(find) = &mut self.find {
            find.located = located;
        }
        if !scroll {
            return;
        }
        // A match nothing can draw still goes to its message.
        let ix = located.map(|located| located.ix).or_else(|| {
            self.rows
                .iter()
                .position(|row| row.key.0 >= hit.start && row.key.0 < SAVED_DRAFT_START)
        });
        let Some(ix) = ix else { return };
        let in_view = located
            .and_then(|located| self.find_match_offset(&located))
            .is_some_and(|(_, clear)| clear);
        if !in_view {
            self.list.pause_following_tail();
            self.list.scroll_to(ListOffset {
                item_ix: ix,
                offset_in_item: px(0.),
            });
            if let Some(find) = &mut self.find {
                find.settle = located.is_some();
            }
        }
    }
    /// After layout: the row scrolled to is measured now, so move the match
    /// itself a third of the way down the viewport, clear of the bar.
    pub(super) fn settle_find(&mut self, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else { return };
        if !std::mem::take(&mut find.settle) {
            return;
        }
        let Some(located) = find.located else { return };
        let Some((offset, clear)) = self.find_match_offset(&located) else {
            return;
        };
        if clear {
            return;
        }
        let viewport = self.list.viewport_bounds().size.height;
        let lead = (viewport * 0.3).min(px(240.)).max(px(TOP_GUARD));
        self.list.scroll_by(offset - lead);
        cx.notify();
    }

    /// What the rows mark this frame: the bar's query, else a saved search
    /// hit's.
    pub(super) fn sync_search_mark(&mut self) {
        let find = self
            .find
            .as_ref()
            .filter(|find| find.open)
            .and_then(|find| Some((find.matcher.clone()?, find.located)));
        self.mark = if let Some((matcher, located)) = find {
            Some(SearchMark {
                matcher,
                target: match located {
                    Some(Located {
                        key,
                        index: Some(index),
                        ..
                    }) => Target::Match { row: key, index },
                    _ => Target::None,
                },
            })
        } else if let Some((start, query)) = &self.search_match {
            let target = Target::Message(*start);
            match self.mark.take() {
                Some(mark) if mark.matcher.is_literal(query) => Some(SearchMark {
                    matcher: mark.matcher,
                    target,
                }),
                _ => Matcher::literal(query).map(|matcher| SearchMark { matcher, target }),
            }
        } else {
            None
        };
    }
    /// A tool row the find matched: `Some(true)` when it is the current match.
    pub(super) fn find_tool_mark(&self, start: usize) -> Option<bool> {
        let find = self.find.as_ref().filter(|find| find.open)?;
        let entry = find
            .index
            .binary_search_by_key(&start, |entry| entry.start)
            .ok()
            .map(|at| &find.index[at])
            .filter(|entry| entry.kind == Kind::Tool && entry.matches > 0)?;
        Some(
            find.current
                .and_then(|current| find.hits.get(current))
                .is_some_and(|hit| hit.start == entry.start),
        )
    }

    /// The bar, floating over the transcript's top right corner.
    pub(super) fn find_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let find = self.find.as_ref().filter(|find| find.open)?;
        let empty = find.field.read(cx).content.is_empty();
        let loading = self.history_loading || find.awaiting_history;
        let count = if find.invalid {
            "Invalid regex".into()
        } else if empty {
            String::new()
        } else if find.hits.is_empty() {
            if loading {
                "Searching…"
            } else {
                "No results"
            }
            .into()
        } else {
            format!(
                "{} of {}",
                find.current.map_or(0, |current| current + 1),
                find.hits.len()
            )
        };
        let bad = find.invalid || (!empty && find.hits.is_empty() && !loading);
        let can_step = !find.hits.is_empty();
        let field = find.field.clone();
        let toggle = |id: &'static str, label: &'static str, title: &'static str, on: bool| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(title)
                .debug_selector(move || format!("transcript-find-{id}"))
                .aria_toggled(if on {
                    gpui::Toggled::True
                } else {
                    gpui::Toggled::False
                })
                .size(px(22.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .text_size(px(11.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(content(if on { 1. } else { 0.6 }))
                .when(on, |d| d.bg(accent_color().opacity(0.25)))
                .hover(|s| s.bg(content(0.1)))
                .child(label)
        };
        let query = div()
            .id("transcript-find-query")
            .debug_selector(|| "transcript-find-query".into())
            .h(px(26.))
            .w(px(300.))
            .min_w_0()
            .flex()
            .items_center()
            .gap_1()
            .pl_2()
            .pr_1()
            .rounded_md()
            .border_1()
            .border_color(if bad {
                rgb(0xf87171).opacity(0.55).into()
            } else {
                content(0.1)
            })
            .bg(content(0.06))
            // Anywhere in the box, not only on its text.
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if let Some(field) = this.find_field() {
                        window.focus(&field.focus_handle(cx), cx);
                    }
                }),
            )
            .child(div().flex_1().min_w_0().child(field))
            .child(
                div()
                    .debug_selector(|| "transcript-find-count".into())
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(if bad {
                        rgb(0xf87171).into()
                    } else {
                        content(0.45)
                    })
                    .child(count),
            )
            .child(
                toggle("match-case", "Aa", "Match Case", find.options.case).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.toggle_find_option(|options| options.case = !options.case, cx)
                    },
                )),
            )
            .child(
                toggle("whole-word", "ab", "Match Whole Word", find.options.word).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.toggle_find_option(|options| options.word = !options.word, cx)
                    }),
                ),
            )
            .child(
                toggle(
                    "use-regex",
                    ".*",
                    "Use Regular Expression",
                    find.options.regex,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_find_option(|options| options.regex = !options.regex, cx)
                })),
            );
        let bar = div()
            .id("transcript-find")
            .debug_selector(|| "transcript-find".into())
            .key_context(FIND_CONTEXT)
            .role(Role::Toolbar)
            .aria_label("Find in conversation")
            // A narrow pane shrinks the query box, not the buttons.
            .min_w_0()
            .occlude()
            .flex()
            .items_center()
            .gap_1()
            .p_1()
            .rounded(px(10.))
            .border_1()
            .border_color(content(0.1))
            .bg(floating_fill())
            .shadow(vec![
                gpui::BoxShadow::new(px(0.), px(6.), black(0.25))
                    .blur_radius(px(20.))
                    .spread_radius(px(-4.)),
            ])
            .font_family(crate::fonts::mono())
            // A press on a button is not a wish to leave the field: without
            // this the transcript would take the keyboard.
            .on_mouse_down(gpui::MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_action(cx.listener(|this, _: &DismissFind, window, cx| this.close_find(window, cx)))
            .on_action(
                cx.listener(|this, _: &FindNext, window, cx| this.step_find(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &FindPrevious, window, cx| this.step_find(true, window, cx)),
            )
            .on_action(cx.listener(|this, _: &MatchCase, _, cx| {
                this.toggle_find_option(|options| options.case = !options.case, cx)
            }))
            .on_action(cx.listener(|this, _: &WholeWord, _, cx| {
                this.toggle_find_option(|options| options.word = !options.word, cx)
            }))
            .on_action(cx.listener(|this, _: &UseRegex, _, cx| {
                this.toggle_find_option(|options| options.regex = !options.regex, cx)
            }))
            .child(query)
            .child(
                icon_action(
                    "transcript-find-previous",
                    "Previous Match",
                    "chevron-up",
                    can_step,
                )
                .size(px(24.))
                .on_click(cx.listener(|this, _, window, cx| this.step_find(true, window, cx))),
            )
            .child(
                icon_action(
                    "transcript-find-next",
                    "Next Match",
                    "chevron-down",
                    can_step,
                )
                .size(px(24.))
                .on_click(cx.listener(|this, _, window, cx| this.step_find(false, window, cx))),
            )
            .child(
                icon_action("transcript-find-close", "Close", "x", true)
                    .size(px(24.))
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            );
        // A band across the pane's top with the bar at its right end, so the
        // bar is never wider than the pane.
        Some(
            div()
                .absolute()
                .top(px(8.))
                .left(px(BAR_INSET))
                .right(px(BAR_INSET))
                .flex()
                .justify_end()
                .child(bar)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext, WindowHandle};

    fn row(role: &str, text: &str) -> Row {
        Row {
            role: role.into(),
            text: text.into(),
            first: true,
            sent_at: None,
        }
    }
    fn tool(id: &str, command: &str) -> Row {
        let mut call = ToolCall::new(id, "Bash");
        call.input = serde_json::json!({ "command": command }).to_string();
        call.state = ToolState::Completed;
        row("tool", &serde_json::to_string(&call).unwrap())
    }
    fn open(cx: &mut TestAppContext, rows: Vec<Row>) -> WindowHandle<TranscriptView> {
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            input::bind(cx);
            bind(cx);
        });
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|_| TranscriptView::new())
            })
            .unwrap()
        });
        window
            .update(cx, |view, _, cx| view.patch(0, rows, cx))
            .unwrap();
        window
    }
    /// Opens the bar and types `query` into it.
    fn find(window: WindowHandle<TranscriptView>, cx: &mut VisualTestContext, query: &str) {
        window
            .update(cx, |view, window, cx| {
                view.open_find(window, cx);
                let field = view.find_field().unwrap();
                field.update(cx, |field, cx| field.set_text(query.into(), cx));
            })
            .unwrap();
        cx.run_until_parked();
    }
    fn state(view: &TranscriptView) -> (Option<usize>, usize) {
        let find = view.find.as_ref().unwrap();
        (find.current, find.hits.len())
    }
    /// The text the current match's row marks as current.
    fn current_text(view: &TranscriptView) -> Option<String> {
        let mark = view.mark.as_ref()?;
        let markdown::Target::Match { row, index } = mark.target else {
            return None;
        };
        let row = view.rows.iter().find(|r| r.key == row)?;
        let text = match &row.body {
            Body::Markdown(md) => markdown::search_segments(md).join("\n"),
            Body::Plain(text) => text.to_string(),
            _ => return None,
        };
        let mut passed = 0;
        for line in text.split('\n') {
            let ranges = mark.matcher.ranges(line);
            if let Some(range) = ranges.get(index - passed) {
                return Some(line[range.clone()].to_owned());
            }
            passed += ranges.len();
        }
        None
    }

    #[gpui::test]
    fn every_match_is_counted_and_stepping_wraps_and_marks_one_match(cx: &mut TestAppContext) {
        let window = open(
            cx,
            vec![
                row("user", "Where is the needle?"),
                row(
                    "assistant",
                    "A **nee**dle here and a Needle there.\n\n```rust\nlet needle = 1;\nlet other = needle + NEEDLE;\n```\n\n| a | b |\n|---|---|\n| needle | no |",
                ),
            ],
        );
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        find(window, cx, "needle");
        window
            .update(cx, |view, window, cx| {
                // The prompt, two in the paragraph (one across bold text),
                // three in the code and one in the table.
                assert_eq!(state(view), (Some(0), 7));
                for expected in [1, 2, 3, 4, 5, 6, 0, 1] {
                    view.step_find(false, window, cx);
                    assert_eq!(state(view).0, Some(expected));
                }
                view.step_find(true, window, cx);
                view.step_find(true, window, cx);
                assert_eq!(state(view).0, Some(6), "stepping back wraps to the last");
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, window, cx| {
                view.step_find(false, window, cx);
                view.step_find(false, window, cx);
                view.step_find(false, window, cx);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                assert_eq!(state(view).0, Some(2));
                assert_eq!(current_text(view).as_deref(), Some("Needle"));
                // Match Case leaves the lower-case ones.
                view.toggle_find_option(|options| options.case = true, cx);
                assert_eq!(state(view).1, 5);
                view.toggle_find_option(|options| options.case = false, cx);
            })
            .unwrap();
        find(window, cx, "need");
        window
            .update(cx, |view, _, cx| {
                assert_eq!(state(view).1, 7);
                view.toggle_find_option(|options| options.word = true, cx);
                assert_eq!(state(view).1, 0, "no whole word is \"need\"");
                view.toggle_find_option(|options| options.word = false, cx);
                view.toggle_find_option(|options| options.regex = true, cx);
            })
            .unwrap();
        find(window, cx, "ne+dle\\b");
        window
            .update(cx, |view, _, _| assert_eq!(state(view).1, 7))
            .unwrap();
        find(window, cx, "(needle");
        window
            .update(cx, |view, window, cx| {
                let find = view.find.as_ref().unwrap();
                assert!(find.invalid);
                assert!(find.hits.is_empty());
                view.close_find(window, cx);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, _| {
                assert!(!view.find_open());
                assert!(view.mark.is_none(), "closing clears every mark");
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_match_in_folded_work_a_closed_group_or_a_thought_opens_them(cx: &mut TestAppContext) {
        let window = open(
            cx,
            vec![
                row("user", "Fix it"),
                row("reasoning", "The culprit may be in parser.rs."),
                tool("one", "cat src/parser.rs"),
                tool("two", "cargo test"),
                row("assistant", "Fixed the parser."),
            ],
        );
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        window
            .update(cx, |view, _, cx| {
                view.fold_work = true;
                view.rebuild(0, cx);
                assert!(
                    !view
                        .rows
                        .iter()
                        .any(|row| matches!(row.body, Body::Tool { .. })),
                    "the settled turn folds its work"
                );
            })
            .unwrap();
        cx.run_until_parked();
        find(window, cx, "parser");
        window
            .update(cx, |view, window, cx| {
                // The thought, the first command and the answer.
                assert_eq!(state(view), (Some(0), 3));
                assert_eq!(current_text(view).as_deref(), Some("parser"));
                assert!(view.expanded.contains(&1), "the thought is opened");
                assert_eq!(view.work_folds.get(&1), Some(&true));
                view.step_find(false, window, cx);
                let located = view.find.as_ref().unwrap().located.unwrap();
                assert_eq!(located.index, None, "a call is marked as a row");
                assert!(matches!(view.rows[located.ix].body, Body::Tool { .. }));
                assert_eq!(view.find_tool_mark(2), Some(true));
                assert_eq!(view.find_tool_mark(3), None);
                view.step_find(false, window, cx);
                assert_eq!(view.find_tool_mark(2), Some(false));
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_match_below_a_prompts_clamp_opens_the_prompt_and_new_rows_are_found(
        cx: &mut TestAppContext,
    ) {
        let long = format!("{}\nthe needle is down here", "line\n".repeat(400));
        let window = open(
            cx,
            vec![row("user", &long), row("assistant", "Nothing here.")],
        );
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        find(window, cx, "needle");
        window
            .update(cx, |view, _, cx| {
                assert_eq!(state(view), (Some(0), 1));
                assert!(view.expanded_prompts.contains(&0));
                assert!(view.find.as_ref().unwrap().located.is_some());
                // A reply that arrives while the bar is open is searched too,
                // without moving the reader off their match.
                view.patch(2, vec![row("user", "Another needle?")], cx);
                assert_eq!(state(view), (Some(0), 2));
            })
            .unwrap();
    }

    #[gpui::test]
    fn the_bar_takes_the_keyboard_and_escape_gives_it_back(cx: &mut TestAppContext) {
        let window = open(
            cx,
            vec![
                row("user", "alpha beta"),
                row("assistant", "beta gamma beta"),
            ],
        );
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        window
            .update(cx, |view, window, cx| {
                window.focus(view.selection_focus.as_ref().unwrap(), cx);
                view.open_find(window, cx);
            })
            .unwrap();
        cx.run_until_parked();
        // The bar stays inside the pane, however narrow, and keeps its buttons.
        for width in [900., 300.] {
            cx.simulate_resize(gpui::size(px(width), px(600.)));
            cx.run_until_parked();
            let bar = cx.debug_bounds("transcript-find").expect("the find bar");
            let query = cx.debug_bounds("transcript-find-query").unwrap();
            let close = cx.debug_bounds("transcript-find-use-regex").unwrap();
            assert!(bar.left() >= px(0.) && bar.right() <= px(width), "{bar:?}");
            assert!(query.left() >= bar.left() && close.right() <= query.right());
            assert_eq!(close.size.width, px(22.));
        }
        cx.simulate_input("beta");
        cx.run_until_parked();
        window
            .update(cx, |view, _, _| assert_eq!(state(view), (Some(0), 3)))
            .unwrap();
        cx.simulate_keystrokes("enter");
        cx.simulate_keystrokes("enter");
        window
            .update(cx, |view, _, _| assert_eq!(state(view).0, Some(2)))
            .unwrap();
        cx.simulate_keystrokes("shift-enter");
        window
            .update(cx, |view, _, cx| {
                assert_eq!(state(view).0, Some(1));
                assert_eq!(
                    view.find_field().unwrap().read(cx).content,
                    "beta",
                    "Shift+Enter steps back instead of adding a line"
                );
            })
            .unwrap();
        cx.simulate_keystrokes("alt-c");
        window
            .update(cx, |view, _, _| {
                assert!(view.find.as_ref().unwrap().options.case)
            })
            .unwrap();
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(cx.debug_bounds("transcript-find").is_none());
        window
            .update(cx, |view, window, cx| {
                assert!(!view.find_open());
                assert!(
                    view.selection_focus.as_ref().unwrap().is_focused(window),
                    "the keyboard returns to where it was"
                );
                // Opened again, the query is still there.
                view.open_find(window, cx);
                assert_eq!(view.find_field().unwrap().read(cx).content, "beta");
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, _| {
                assert_eq!(state(view).1, 3);
                assert!(
                    view.find.as_ref().unwrap().options.case,
                    "the options stay as they were left"
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_saved_search_hit_takes_over_from_the_bar(cx: &mut TestAppContext) {
        let window = open(
            cx,
            vec![row("user", "alpha beta"), row("assistant", "beta gamma")],
        );
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        find(window, cx, "alpha");
        window
            .update(cx, |view, _, cx| {
                assert_eq!(state(view), (Some(0), 1));
                view.reveal_search(1, "beta", cx);
                assert!(!view.find_open());
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, window, cx| {
                let mark = view.mark.as_ref().expect("the saved hit is marked");
                assert!(mark.matcher.is_literal("beta"));
                assert_eq!(mark.target, markdown::Target::Message(1));
                // Opening the bar and closing it clears the saved marks too.
                view.open_find(window, cx);
                view.close_find(window, cx);
                assert!(view.search_match.is_none());
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_match_above_the_displayed_page_of_a_long_chat_loads_it(cx: &mut TestAppContext) {
        let rows: Vec<Row> = (0..40)
            .flat_map(|turn| {
                [
                    row("user", &format!("Question {turn}")),
                    row("assistant", &format!("Answer number{turn}.")),
                ]
            })
            .collect();
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            input::bind(cx);
            bind(cx);
        });
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|_| TranscriptView::new())
            })
            .unwrap()
        });
        window
            .update(cx, |view, _, cx| {
                view.mono_mode("mono", 0xffffff, "Mono");
                view.install_prepared_history(history::PreparedHistory::new(rows, true), cx);
                assert!(view.history_start > 0);
            })
            .unwrap();
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        find(window, cx, "number3.");
        cx.run_until_parked();
        window
            .update(cx, |view, _, _| {
                assert_eq!(state(view), (Some(0), 1));
                assert!(view.history_start <= 7, "{}", view.history_start);
                let find = view.find.as_ref().unwrap();
                assert!(!find.awaiting_history);
                let located = find.located.expect("the old answer is drawn");
                assert_eq!(located.key.0, 7);
            })
            .unwrap();
    }

    #[gpui::test]
    fn find_steps_to_a_match_in_a_continuation_code_part_and_brings_it_into_view(
        cx: &mut TestAppContext,
    ) {
        use gpui::{Bounds, WindowBounds, WindowOptions, point, size};
        let code = (1..=48)
            .map(|n| {
                if n == 2 || n == 30 {
                    format!("line {n:02} needle")
                } else {
                    format!("line {n:02} filler")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            input::bind(cx);
            bind(cx);
        });
        let window = cx.update(|cx| {
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(700.), px(500.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| cx.new(|_| TranscriptView::new()),
            )
            .unwrap()
        });
        window
            .update(cx, |view, _, cx| {
                view.patch(
                    0,
                    vec![row("assistant", &format!("```text\n{code}\n```"))],
                    cx,
                );
                view.list.pause_following_tail();
                view.list.scroll_to(ListOffset {
                    item_ix: 0,
                    offset_in_item: px(0.),
                });
            })
            .unwrap();
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        cx.refresh().unwrap();
        cx.run_until_parked();

        find(window, cx, "needle");
        window
            .update(cx, |view, window, cx| {
                assert_eq!(state(view), (Some(0), 2));
                view.step_find(false, window, cx);
            })
            .unwrap();
        for _ in 0..3 {
            cx.refresh().unwrap();
            cx.run_until_parked();
        }
        window
            .update(cx, |view, _, _| {
                assert_eq!(state(view), (Some(1), 2));
                assert_eq!(current_text(view).as_deref(), Some("needle"));
                let located = view
                    .find
                    .as_ref()
                    .unwrap()
                    .located
                    .expect("continuation match is located");
                assert!(matches!(
                    &view.rows[located.ix].body,
                    Body::Markdown(md)
                        if matches!(&md.part, Part::Code { lines, .. } if lines.start == 24)
                ));
                let bounds = view.list.bounds_for_item(located.ix).unwrap();
                // Line 30 is index 5 in the 24..48 part, with no 10px top padding.
                assert_eq!(
                    view.find_match_depth(&located, bounds.size.height),
                    px(5. * 20.)
                );
                let (_, clear) = view
                    .find_match_offset(&located)
                    .expect("continuation row is measured");
                assert!(
                    clear,
                    "match in the continuation part is scrolled into view"
                );
            })
            .unwrap();
        let viewport = window
            .update(cx, |view, _, _| view.list.viewport_bounds())
            .unwrap();
        let line_30 = cx
            .debug_bounds("code-line-29")
            .expect("matched line in continuation part is drawn");
        assert!(
            line_30.top() >= viewport.top() && line_30.bottom() <= viewport.bottom(),
            "line 30 ({line_30:?}) is within viewport ({viewport:?})"
        );
    }
}
