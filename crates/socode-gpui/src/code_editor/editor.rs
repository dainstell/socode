//! The editor's half of the extension points: where an `Input` in editor mode
//! keeps the providers installed on it and the state they drive, how it asks
//! them, and the setters outside code pushes diagnostics, gutter marks and
//! line decorations through. Compiled as a child of the editor so it can
//! reach the buffer; nothing here runs for an editor without extensions.
use super::*;
use crate::code_editor::{
    CompletionProvider, CompletionRequest, CompletionTrigger, Completions, DiagnosticCounts,
    DocumentInfo, ExternalDiagnostic, GutterMark, GutterSlot, InlineNote, LineDecoration, Location,
    Position, Providers, RowShift, TextEdit,
    markdown::Document,
    popup_place::{self, Area},
};
use crate::editor_analysis::Edit;
use gpui::AsyncApp;
use std::time::Duration;

/// How long a completion item stays selected before its documentation is
/// asked for.
const RESOLVE_PAUSE: Duration = Duration::from_millis(120);

/// Reports the buffer to the hub if it changed and returns its version.
pub(crate) type Flush = Rc<dyn Fn(&mut App) -> u64>;

#[derive(Default)]
pub(super) struct Ext {
    pub(super) providers: Providers,
    pub(super) doc: Option<Rc<DocumentInfo>>,
    pub(super) flush: Option<Flush>,
    /// Caret, buffer length and scroll as of the last draw; a difference
    /// closes what was anchored to the old place.
    seen: Option<(usize, usize, Pixels)>,
    completion_doc: Option<(usize, Document)>,
    completion_resolve: Option<Task<()>>,
    /// The provider's last answer, moved along with the word being typed.
    completion_cache: Option<CompletionCache>,
    pub(super) hover: Option<popups::HoverPopup>,
    pub(super) hover_probe: Option<Range<usize>>,
    /// The hover was asked for at the caret, not by resting the mouse.
    pub(super) hover_pinned: bool,
    pub(super) hover_task: Option<Task<()>>,
    pub(super) signature: Option<popups::SignaturePopup>,
    /// A signature is showing or on its way, so caret moves ask again.
    pub(super) signature_live: bool,
    pub(super) signature_task: Option<Task<()>>,
    pub(super) link_probe: Option<Range<usize>>,
    pub(super) link_task: Option<Task<()>>,
    pub(super) navigation: Option<Task<()>>,
    /// Delayed timer that opens a loading popup when definition/usages lookup
    /// takes more than a moment.
    pub(super) navigation_loading: Option<Task<()>>,
    /// Caret and text when the in-flight navigation request started; a caret
    /// move or edit cancels the request and closes any loading popup.
    pub(super) navigation_origin: Option<(usize, SharedString)>,
    pub(super) picker: Option<popups::Picker>,
    pub(super) gutter_menu: Option<popups::GutterMenuState>,
    /// The code actions list (⌥↩), while it is open.
    pub(super) actions_menu: Option<refactor_ui::ActionsMenu>,
    /// The rename field (⇧F6), while it is open.
    pub(super) rename: Option<refactor_ui::RenameField>,
    /// The rename or code action waiting on its provider.
    pub(super) refactor_task: Option<Task<()>>,
    pub(super) gutter_tip: Option<(SharedString, f32)>,
    /// Where the mouse last was over the text and whether the link
    /// modifier was held, to tell a real move from a replayed one.
    pub(super) pointer: Option<(Point<Pixels>, bool)>,
    marks_moved: [bool; 2],
}

impl Code {
    pub(super) fn ext_mut(&mut self) -> &mut Ext {
        self.ext.get_or_insert_with(Default::default)
    }
    pub(super) fn decor_mut(&mut self) -> &mut Decor {
        Rc::make_mut(self.decor.get_or_insert_with(Default::default))
    }
    /// The provider's answer as it serves `(source, at)`: the one given
    /// for an earlier stretch of the word at the caret, moved here. The
    /// flag says that it is all the provider has for this word, so there
    /// is no need to ask again. Empty when the caret is somewhere else.
    pub(super) fn cached_completions(
        &mut self,
        source: &SharedString,
        at: usize,
    ) -> (Vec<CompletionItem>, bool) {
        let Some(mut cache) = self
            .ext
            .as_mut()
            .and_then(|ext| ext.completion_cache.take())
        else {
            return (Vec::new(), false);
        };
        if cache.source != *source || cache.at != at {
            let items = std::mem::take(&mut cache.items);
            let moved =
                crate::code_editor::shift_completions(items, &cache.source, cache.at, source, at);
            let Some(items) = moved else {
                return (Vec::new(), false);
            };
            cache.items = items;
            cache.source = source.clone();
            cache.at = at;
        }
        let word = at - crate::code_editor::local_completion::word_start(source, at);
        // A provider narrows its list by what was typed when it was asked:
        // a shorter word may have more.
        let whole = !cache.incomplete && word >= cache.word;
        let items = cache.items.clone();
        self.ext_mut().completion_cache = Some(cache);
        (items, whole)
    }
    /// Remembers what the provider answered for `(source, at)`.
    pub(super) fn cache_completions(
        &mut self,
        source: &SharedString,
        at: usize,
        answer: &Completions,
    ) {
        self.ext_mut().completion_cache = Some(CompletionCache {
            source: source.clone(),
            at,
            items: answer.items.clone(),
            incomplete: answer.incomplete,
            word: at - crate::code_editor::local_completion::word_start(source, at),
        });
    }
    pub(super) fn document(&self) -> Rc<DocumentInfo> {
        self.ext
            .as_ref()
            .and_then(|ext| ext.doc.clone())
            .unwrap_or_else(|| Rc::new(DocumentInfo::new(&self.path, "")))
    }
    /// Called with the line starts from before an edit, while `offsets`
    /// already holds the new ones.
    pub(super) fn remap_decor(&mut self, edit: Edit, old_offsets: &[usize], text: &str) {
        let Some(decor) = &mut self.decor else {
            return;
        };
        let rows = RowShift::new(edit, old_offsets, &self.offsets, text);
        let moved = Rc::make_mut(decor).remap(edit, rows);
        if let Some(ext) = &mut self.ext {
            ext.marks_moved[0] |= moved[0];
            ext.marks_moved[1] |= moved[1];
        }
    }
}

struct CompletionCache {
    /// The text and caret `items` are placed on.
    source: SharedString,
    at: usize,
    items: Vec<CompletionItem>,
    incomplete: bool,
    /// How long the word at the caret was when the provider answered.
    word: usize,
}

/// A completion provider and what it is asked with, taken before the pause
/// so the request itself needs nothing from the editor.
pub(super) struct Asked {
    provider: Rc<dyn CompletionProvider>,
    doc: Rc<DocumentInfo>,
    flush: Option<Flush>,
    trigger: CompletionTrigger,
}
impl Asked {
    pub(super) async fn run(
        self,
        source: &SharedString,
        at: usize,
        cx: &mut AsyncApp,
    ) -> Completions {
        // Two updates on purpose: the first one's document event reaches
        // its subscribers before the provider is called in the second.
        let version = cx.update(|cx| self.flush.as_ref().map_or(0, |flush| flush(cx)));
        let request = CompletionRequest {
            at: Position {
                doc: self.doc,
                text: source.clone(),
                offset: at,
                version,
            },
            trigger: self.trigger,
        };
        let task = cx.update(|cx| self.provider.complete(request, cx));
        task.await
    }
}

impl Input {
    /// Says which file this editor shows. `flush` lets a request bring the
    /// document's subscribers up to date first.
    pub(crate) fn set_editor_document(&mut self, doc: Rc<DocumentInfo>, flush: Option<Flush>) {
        if let Some(code) = &mut self.code {
            let ext = code.ext_mut();
            ext.doc = Some(doc);
            ext.flush = flush;
        }
    }
    /// Installs (or replaces) the providers of this editor.
    pub(crate) fn set_editor_providers(&mut self, providers: Providers, cx: &mut Context<Self>) {
        let Some(code) = &mut self.code else {
            return;
        };
        if code.ext.is_none() && providers.is_empty() {
            return;
        }
        let slots = [
            providers.breakpoints.is_some(),
            providers.run_markers.is_some(),
        ];
        code.ext_mut().providers = providers;
        if code.decor.as_ref().map_or([false; 2], |decor| decor.slots) != slots {
            code.decor_mut().slots = slots;
        }
        cx.notify();
    }
    #[allow(dead_code)] // For the feature modules, which land separately.
    pub(crate) fn editor_providers(&self) -> Option<&Providers> {
        Some(&self.code.as_ref()?.ext.as_ref()?.providers)
    }
    /// Replaces what `source` reported. Ranges are bytes of the current text.
    pub(crate) fn set_external_diagnostics(
        &mut self,
        source: &str,
        items: Vec<ExternalDiagnostic>,
        cx: &mut Context<Self>,
    ) {
        let Some(code) = &mut self.code else {
            return;
        };
        if code.decor.is_none() && items.is_empty() {
            return;
        }
        let len = self.content.len();
        let decor = code.decor_mut();
        decor.diagnostics.retain(|item| item.source != source);
        decor.diagnostics.extend(items.into_iter().map(|mut item| {
            item.range = item.range.start.min(len)..item.range.end.min(len);
            item
        }));
        decor.diagnostics.sort_by_key(|item| item.range.start);
        cx.notify();
    }
    pub(crate) fn external_diagnostics(&self) -> &[ExternalDiagnostic] {
        self.code
            .as_ref()
            .and_then(|code| code.decor.as_ref())
            .map_or(&[], |decor| &decor.diagnostics)
    }
    /// The editor's own syntax diagnostics and the outside ones together.
    pub(crate) fn diagnostic_counts(&self) -> DiagnosticCounts {
        let mut counts = DiagnosticCounts::default();
        for (_, severity) in self.code.iter().flat_map(|code| code.diagnostic_ranges()) {
            counts.add(severity);
        }
        counts
    }
    /// Every diagnostic as (offset, severity, text), in file order.
    pub(crate) fn problems(&self) -> Vec<(usize, Severity, SharedString)> {
        let Some(code) = &self.code else {
            return Vec::new();
        };
        let mut problems: Vec<_> = code
            .analysis
            .diagnostics
            .iter()
            .map(|d| {
                (
                    d.from,
                    Severity::parse(&d.severity),
                    SharedString::from(d.message.clone()),
                )
            })
            .chain(
                self.external_diagnostics()
                    .iter()
                    .map(|d| (d.range.start, d.severity, d.label().clone())),
            )
            .collect();
        problems.sort_by_key(|(at, ..)| *at);
        problems
    }
    pub(crate) fn set_gutter_marks(
        &mut self,
        slot: GutterSlot,
        marks: Vec<GutterMark>,
        cx: &mut Context<Self>,
    ) {
        if let Some(code) = &mut self.code
            && (code.decor.is_some() || !marks.is_empty())
        {
            code.decor_mut().marks[slot.index()] = marks;
            cx.notify();
        }
    }
    #[allow(dead_code)] // For the feature modules, which land separately.
    pub(crate) fn gutter_marks(&self, slot: GutterSlot) -> &[GutterMark] {
        self.code
            .as_ref()
            .and_then(|code| code.decor.as_ref())
            .map_or(&[], |decor| &decor.marks[slot.index()])
    }
    pub(crate) fn set_line_decorations(
        &mut self,
        lines: Vec<LineDecoration>,
        cx: &mut Context<Self>,
    ) {
        if let Some(code) = &mut self.code
            && (code.decor.is_some() || !lines.is_empty())
        {
            code.decor_mut().lines = lines;
            cx.notify();
        }
    }
    /// Tints stretches of rows; see [`RowBand`].
    pub(crate) fn set_row_bands(
        &mut self,
        bands: Vec<crate::code_editor::RowBand>,
        cx: &mut Context<Self>,
    ) {
        if let Some(code) = &mut self.code
            && (code.decor.is_some() || !bands.is_empty())
        {
            code.decor_mut().bands = bands;
            cx.notify();
        }
    }
    /// Tints stretches of text; see [`SpanTint`](crate::code_editor::SpanTint).
    pub(crate) fn set_span_tints(
        &mut self,
        mut spans: Vec<crate::code_editor::SpanTint>,
        cx: &mut Context<Self>,
    ) {
        if let Some(code) = &mut self.code
            && (code.decor.is_some() || !spans.is_empty())
        {
            spans.sort_by_key(|span| span.range.start);
            code.decor_mut().spans = spans;
            cx.notify();
        }
    }
    /// Generation bumped on explicit scrolling (ignores layout clamping/paint).
    pub(crate) fn user_scroll(&self) -> u64 {
        self.user_scroll
    }
    /// How far the text is scrolled down, in pixels.
    pub(crate) fn scroll_top(&self) -> f32 {
        self.scroll_y.as_f32()
    }
    /// Scrolls the text without moving the caret.
    pub(crate) fn set_scroll_top(&mut self, top: f32, cx: &mut Context<Self>) {
        let max = self.code_max_scroll_y().as_f32();
        let top = px(top.clamp(0., max.max(0.)));
        if top != self.scroll_y {
            self.scroll_y = top;
            self.user_scroll = self.user_scroll.wrapping_add(1);
            if let Some(code) = &mut self.code {
                code.clear_reveal();
            }
            cx.notify();
        }
    }
    /// Where a zero-based row starts, from the top of the text.
    pub(crate) fn row_top(&self, row: usize) -> f32 {
        match &self.code {
            Some(code) => code.top(row.min(code.offsets.len()), self.line_height),
            None => 0.,
        }
    }
    /// Height of the part of the editor that shows text, once it was drawn.
    pub(crate) fn viewport_height(&self) -> f32 {
        self.bounds.map_or(0., |bounds| bounds.size.height.as_f32())
    }
    pub(crate) fn set_inline_notes(&mut self, notes: Vec<InlineNote>, cx: &mut Context<Self>) {
        if let Some(code) = &mut self.code
            && (code.decor.is_some() || !notes.is_empty())
        {
            code.decor_mut().notes = notes;
            cx.notify();
        }
    }
    /// Scrolls a zero-based row into view, centred, leaving the caret alone.
    pub(crate) fn reveal_row(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(code) = &mut self.code else {
            return;
        };
        let row = row.min(code.offsets.len() - 1);
        let top = code.top(row, self.line_height);
        let height = self.bounds.map_or(0., |b| b.size.height.as_f32());
        let scroll = self.scroll_y.as_f32();
        if top < scroll || top + self.line_height > scroll + height {
            self.scroll_y = px((top - height / 2.).max(0.));
            self.user_scroll = self.user_scroll.wrapping_add(1);
            code.clear_reveal();
            cx.notify();
        }
    }
    /// The caret as a byte offset.
    pub(crate) fn caret(&self) -> usize {
        self.cursor()
    }
    /// Moves the caret within this file as a jump Back can undo.
    pub(crate) fn jump_to_offset(&mut self, offset: usize, cx: &mut Context<Self>) {
        let Some(code) = &self.code else {
            return;
        };
        let path = code.document().path.clone();
        let from = Location::of(&path, &self.content, self.cursor());
        let to = Location::of(&path, &self.content, offset);
        crate::code_editor::hub(cx).update(cx, |hub, cx| hub.jump(from, to, cx));
        self.select_range(offset..offset, cx);
    }
    /// Applies edits that do not overlap as one undo step. `primary` names
    /// the edit the caret ends in and where inside its text; without it the
    /// caret lands after the last edit. Returns whether they were applied.
    pub(crate) fn apply_edits(
        &mut self,
        edits: &[TextEdit],
        primary: Option<(usize, usize)>,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut order: Vec<usize> = (0..edits.len()).collect();
        order.sort_by_key(|n| edits[*n].range.start);
        let mut end = 0;
        for n in &order {
            let range = &edits[*n].range;
            if range.start < end
                || range.end < range.start
                || range.end > self.content.len()
                || !self.content.is_char_boundary(range.start)
                || !self.content.is_char_boundary(range.end)
            {
                return false;
            }
            end = range.end;
        }
        let (Some(first), Some(last)) = (order.first(), order.last()) else {
            return false;
        };
        let span = edits[*first].range.start..edits[*last].range.end;
        let mut text = String::new();
        let mut at = span.start;
        let mut caret = None;
        for n in order {
            let edit = &edits[n];
            text.push_str(&self.content[at..edit.range.start]);
            if let Some((_, cursor)) = primary.filter(|(primary, _)| *primary == n) {
                caret = Some(text.len() + cursor.min(edit.text.len()));
            }
            text.push_str(&edit.text);
            at = edit.range.end;
        }
        let before = self.content.clone();
        let caret = caret.unwrap_or(text.len());
        self.replace_bytes(span, &text, caret, cx);
        self.content != before
    }

    pub(super) fn completion_request(&self, typed: Option<char>, explicit: bool) -> Option<Asked> {
        let code = self.code.as_ref()?;
        let ext = code.ext.as_ref()?;
        let provider = ext.providers.completion.clone()?;
        let doc = code.document();
        let trigger = if explicit {
            CompletionTrigger::Invoked
        } else {
            match typed? {
                c if c.is_alphanumeric() || c == '_' => CompletionTrigger::Typed,
                c if provider.trigger_characters(&doc).contains(c) => {
                    CompletionTrigger::Character(c)
                }
                _ => return None,
            }
        };
        Some(Asked {
            provider,
            doc,
            flush: ext.flush.clone(),
            trigger,
        })
    }
    pub(super) fn apply_completion(&mut self, item: CompletionItem, cx: &mut Context<Self>) {
        if self.has_carets() {
            self.complete_at_carets(item, cx);
            return;
        }
        let cursor = item.cursor.unwrap_or(item.insert.len());
        if !item.additional_edits.is_empty() {
            let mut edits = item.additional_edits;
            edits.push(TextEdit {
                range: item.replace.clone(),
                text: item.insert.clone(),
            });
            if self.apply_edits(&edits, Some((edits.len() - 1, cursor)), cx) {
                return;
            }
        }
        self.replace_bytes(item.replace, &item.insert, cursor, cx);
    }
    /// Shows the documentation of the selected completion, asking the
    /// provider for it the first time an item without any is selected.
    pub(super) fn completion_selected(&mut self, cx: &mut Context<Self>) {
        let Some(code) = &mut self.code else {
            return;
        };
        let doc = code.document();
        let Some(ext) = &mut code.ext else {
            return;
        };
        ext.completion_doc = None;
        ext.completion_resolve = None;
        let index = code.completion_index;
        let Some(item) = code.completions.get(index) else {
            return;
        };
        if let Some(text) = &item.documentation {
            if !text.trim().is_empty() {
                ext.completion_doc = Some((index, Document::new(text)));
            }
            return;
        }
        let Some(provider) = ext.providers.completion.clone() else {
            return;
        };
        let item = item.clone();
        let source = code.completion_source.clone();
        ext.completion_resolve = Some(cx.spawn(async move |this, cx| {
            // The selection changes with every letter while a word is
            // typed; only the one it rests on is worth a question.
            cx.background_executor().timer(RESOLVE_PAUSE).await;
            let Some(task) = cx.update(|cx| provider.resolve(&doc, &item, cx)) else {
                return;
            };
            let text = task.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                if let Some(code) = &mut this.code
                    && code.completion_source == source
                    && code.completion_index == index
                    && let Some(item) = code.completions.get_mut(index)
                {
                    let shown = (!text.trim().is_empty()).then(|| (index, Document::new(&text)));
                    // Remembered either way, so stepping back does not ask again.
                    item.documentation = Some(text);
                    code.ext_mut().completion_doc = shown;
                    cx.notify();
                }
            });
        }));
    }
    /// The selected item's documentation, beside the list or past it, and
    /// nothing when there is no room that leaves the list and the caret's
    /// line uncovered.
    pub(super) fn completion_documentation(
        &self,
        container: (f32, f32),
        list: Area,
        line: Area,
    ) -> Option<AnyElement> {
        let code = self.code.as_ref()?;
        let (index, doc) = code.ext.as_ref()?.completion_doc.as_ref()?;
        if *index != code.completion_index {
            return None;
        }
        let area = popup_place::documentation(container, list, line)?;
        Some(
            crate::code_editor::markdown::surface()
                .id("editor-completion-documentation")
                .debug_selector(|| "editor-completion-documentation".into())
                .absolute()
                .left(px(area.x))
                .top(px(area.y))
                .w(px(area.w))
                .max_h(px(area.h))
                .overflow_y_scroll()
                .px_2()
                .py_1p5()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(doc.render("completion-documentation"))
                .into_any_element(),
        )
    }
    #[cfg(test)]
    pub(crate) fn completion_documentation_text(&self) -> Option<SharedString> {
        let code = self.code.as_ref()?;
        let (index, doc) = code.ext.as_ref()?.completion_doc.as_ref()?;
        (*index == code.completion_index).then(|| doc.text.clone())
    }

    /// Asks a provider about `offset` after `delay`, once the document's
    /// subscribers have the current text. `done` runs only if the buffer is
    /// still the one that was asked about.
    pub(super) fn ask<T: 'static>(
        &self,
        offset: usize,
        delay: Duration,
        window: &Window,
        cx: &mut Context<Self>,
        call: impl FnOnce(Position, &mut App) -> Task<T> + 'static,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) -> Task<()> {
        let (doc, flush) = self.code.as_ref().map_or_else(
            || (Rc::new(DocumentInfo::new("", "")), None),
            |code| {
                (
                    code.document(),
                    code.ext.as_ref().and_then(|ext| ext.flush.clone()),
                )
            },
        );
        let text = self.content.clone();
        cx.spawn_in(window, async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let Ok(version) = cx.update(|_, cx| flush.map_or(0, |flush| flush(cx))) else {
                return;
            };
            let position = Position {
                doc,
                text: text.clone(),
                offset,
                version,
            };
            let Ok(task) = cx.update(|_, cx| call(position, cx)) else {
                return;
            };
            let value = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.content == text {
                    done(this, value, window, cx);
                }
            });
        })
    }

    /// Runs on every draw: closes popovers the caret or the view moved away
    /// from, keeps signature help following the caret, and tells gutter
    /// providers when an edit moved their marks.
    pub(in crate::input) fn sync_code_overlays(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let seen = (self.cursor(), self.content.len(), self.scroll_y);
        let Some(code) = &mut self.code else {
            return;
        };
        // Most editors have no extension: nothing below is built for them,
        // and the document is only named once a provider is to be told.
        let Some(ext) = &mut code.ext else {
            return;
        };
        for slot in GutterSlot::ALL {
            if std::mem::take(&mut ext.marks_moved[slot.index()])
                && let Some(provider) = ext.providers.gutter(slot).cloned()
                && let Some(decor) = &code.decor
            {
                let marks = decor.marks[slot.index()].clone();
                let doc =
                    (ext.doc.clone()).unwrap_or_else(|| Rc::new(DocumentInfo::new(&code.path, "")));
                // The provider may reach back into the editor's owner.
                cx.defer(move |cx| provider.moved(&doc, &marks, cx));
            }
        }
        // Cancel in-flight navigation and its loading popup on any caret move
        // or edit, including same-length replacements.
        if let Some((cursor, content)) = &ext.navigation_origin
            && (*cursor != seen.0 || *content != self.content)
        {
            ext.navigation = None;
            ext.navigation_loading = None;
            ext.navigation_origin = None;
            if ext.picker.as_ref().is_some_and(|picker| picker.loading) {
                ext.picker = None;
            }
        }
        // The first draw has nothing older to compare with.
        let Some(last) = ext.seen.replace(seen) else {
            return;
        };
        if last == seen {
            return;
        }
        let moved = (last.0, last.1) != (seen.0, seen.1);
        ext.hover = None;
        ext.hover_task = None;
        ext.hover_probe = None;
        ext.hover_pinned = false;
        if moved && ext.signature_live {
            self.request_signature(window, cx);
        }
    }
    /// A character was typed (not pasted, not composed).
    pub(in crate::input) fn code_typed(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(code) = &self.code else {
            return;
        };
        let Some(provider) = code
            .ext
            .as_ref()
            .and_then(|ext| ext.providers.signature.as_ref())
        else {
            return;
        };
        let mut chars = text.chars();
        if let (Some(typed), None) = (chars.next(), chars.next())
            && provider
                .trigger_characters(&code.document())
                .contains(typed)
        {
            self.request_signature(window, cx);
        }
    }
}
