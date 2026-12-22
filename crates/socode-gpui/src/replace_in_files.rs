//! PyCharm-style centered modal for Replace in Files (Cmd+Shift+R).
use crate::{
    file_icons::file_type_icon,
    input::{self, Input},
    right_panel::{RED_400, spinner, stroke, tabular},
    theme::*,
};
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    HighlightStyle, MouseButton, PromptLevel, Role, ScrollHandle, SharedString, StyledText,
    Subscription, Task, Window, div, point, prelude::*, px, rgb,
};
use socode_core::search::{
    fast,
    project::{self, ReplaceReport, ReplaceTarget, SearchMatch, SearchOptions},
};
use std::{
    collections::HashSet,
    ops::Range,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const MODAL_MAX_WIDTH: f32 = 860.;
const DEBOUNCE_MS: u64 = 80;
const LIST_HEIGHT: f32 = 216.;
const PREVIEW_HEIGHT: f32 = 196.;
const PREVIEW_LINES: u32 = 80;
const PREVIEW_BYTES: u64 = 2 * 1024 * 1024;
const PREVIEW_LINE_CHARS: usize = 400;
const PREVIEW_ROW_HEIGHT: f32 = 19.;

/// Modal width for a given window viewport width.
pub(crate) fn modal_width(viewport: f32) -> f32 {
    MODAL_MAX_WIDTH.min((viewport - 48.).max(320.))
}

fn accent(alpha: f32) -> gpui::Hsla {
    let mut color = accent_color();
    color.a = alpha;
    color
}

/// Which scope the Replace in Files dialog searches and replaces in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Scope {
    Project,
    File,
}

pub(crate) enum Event {
    Close,
    OpenFile { matched: SearchMatch },
    OpenInFindWindow(String),
}

struct ResultRow {
    project: Option<String>,
    source: SearchMatch,
    highlight: Option<Range<usize>>,
}

struct FilePreview {
    file_name: String,
    folder: String,
    line: u32,
    first: u32,
    lines: Vec<SharedString>,
    ranges: Vec<Vec<Range<usize>>>,
    error: Option<SharedString>,
}

pub(crate) struct ReplaceInFilesDialog {
    cwd: String,
    /// When opened from a focused file editor, its path on disk.
    file: Option<String>,
    scope: Scope,
    all_projects: bool,
    unsaved: HashSet<String>,
    query: Entity<Input>,
    replacement: Entity<Input>,
    include: Entity<Input>,
    exclude: Entity<Input>,
    case_sensitive: bool,
    whole_word: bool,
    regex: bool,
    results: Vec<ResultRow>,
    file_count: usize,
    truncated: bool,
    selected: usize,
    pending_select: Option<usize>,
    loading: bool,
    replacing: bool,
    error: Option<String>,
    replace_report: Option<ReplaceReport>,
    cancel: Arc<AtomicBool>,
    debounce: Option<Task<()>>,
    list_scroll: ScrollHandle,
    preview: Option<FilePreview>,
    preview_task: Option<Task<()>>,
    preview_scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Event> for ReplaceInFilesDialog {}

impl Focusable for ReplaceInFilesDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query.focus_handle(cx)
    }
}

impl Drop for ReplaceInFilesDialog {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl ReplaceInFilesDialog {
    pub(crate) fn new(
        cwd: String,
        file: Option<String>,
        initial_query: String,
        unsaved: HashSet<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let scope = if file.is_some() {
            Scope::File
        } else {
            Scope::Project
        };
        let query = cx.new(|cx| {
            let mut input = Input::field("Search", "Search", content(0.35), cx);
            input.set_font_size(13.);
            if !initial_query.is_empty() {
                input.set_text(initial_query, cx);
                let len = input.content.len();
                input.select_range(0..len, cx);
            }
            input
        });
        let replacement = cx.new(|cx| {
            let mut input = Input::field("Replace", "Replace", content(0.35), cx);
            input.set_font_size(13.);
            input
        });
        let include = cx.new(|cx| {
            let mut input = Input::field("files to include", "files to include", content(0.35), cx);
            input.set_font_size(11.5);
            input
        });
        let exclude = cx.new(|cx| {
            let mut input = Input::field("files to exclude", "files to exclude", content(0.35), cx);
            input.set_font_size(11.5);
            input
        });
        let mut subscriptions: Vec<Subscription> = [&query, &include, &exclude]
            .into_iter()
            .map(|input| cx.subscribe(input, |this, _, _: &input::Changed, cx| this.refresh(cx)))
            .collect();
        subscriptions.push(cx.observe_global::<crate::open_projects::OpenProjects>(
            |this: &mut Self, cx| {
                if this.all_projects && this.scope == Scope::Project {
                    this.refresh(cx);
                }
            },
        ));
        let mut this = Self {
            cwd,
            file,
            scope,
            all_projects: false,
            unsaved,
            query,
            replacement,
            include,
            exclude,
            case_sensitive: false,
            whole_word: false,
            regex: false,
            results: Vec::new(),
            file_count: 0,
            truncated: false,
            selected: 0,
            pending_select: None,
            loading: false,
            replacing: false,
            error: None,
            replace_report: None,
            cancel: Arc::new(AtomicBool::new(false)),
            debounce: None,
            list_scroll: ScrollHandle::new(),
            preview: None,
            preview_task: None,
            preview_scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        if !this.query.read(cx).content.trim().is_empty() {
            this.refresh_inner(true, cx);
        }
        this
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut App) {
        self.query.update(cx, |input, cx| {
            let len = input.content.len();
            input.select_range(0..len, cx);
        });
        window.focus(&self.query.focus_handle(cx), cx);
    }

    pub(crate) fn draft_query(&self, cx: &App) -> String {
        self.query.read(cx).content.to_string()
    }

    #[cfg(test)]
    pub(crate) fn scope(&self) -> Scope {
        self.scope
    }

    #[cfg(test)]
    pub(crate) fn target_file(&self) -> Option<&str> {
        self.file.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn set_query(&mut self, text: String, cx: &mut Context<Self>) {
        self.query.update(cx, |input, cx| input.set_text(text, cx));
    }

    #[cfg(test)]
    pub(crate) fn is_loading(&self) -> bool {
        self.loading
    }

    #[cfg(test)]
    pub(crate) fn result_paths(&self) -> Vec<String> {
        self.results.iter().map(|r| r.source.path.clone()).collect()
    }

    fn is_composing(&self, cx: &App) -> bool {
        [&self.query, &self.replacement, &self.include, &self.exclude]
            .into_iter()
            .any(|input| input.read(cx).is_composing())
    }

    fn search_roots(&self, cx: &App) -> Vec<String> {
        if self.scope == Scope::Project && self.all_projects {
            crate::open_projects::local_projects(cx, Some(&self.cwd))
        } else {
            vec![self.cwd.clone()]
        }
    }

    fn options(&self, cx: &App) -> SearchOptions {
        let filter = |input: &Entity<Input>| {
            let text = input.read(cx).content.trim();
            (!text.is_empty()).then(|| text.to_owned())
        };
        SearchOptions {
            cwd: self.cwd.clone(),
            query: self.query.read(cx).content.trim().to_owned(),
            case_sensitive: self.case_sensitive,
            whole_word: self.whole_word,
            regex: self.regex,
            include: if self.scope == Scope::Project {
                filter(&self.include)
            } else {
                None
            },
            exclude: if self.scope == Scope::Project {
                filter(&self.exclude)
            } else {
                None
            },
            search_id: String::new(),
            include_ignored: false,
        }
    }

    fn searches_for_roots(&self, cx: &App) -> Vec<SearchOptions> {
        let options = self.options(cx);
        self.search_roots(cx)
            .into_iter()
            .map(|root| SearchOptions {
                cwd: root,
                ..options.clone()
            })
            .collect()
    }

    fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if scope == Scope::File && self.file.is_none() {
            return;
        }
        if self.scope != scope {
            self.scope = scope;
            self.refresh(cx);
        }
    }

    fn set_all_projects(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.all_projects != on {
            self.all_projects = on;
            self.refresh(cx);
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.replace_report = None;
        self.pending_select = None;
        self.refresh_inner(false, cx);
    }

    fn refresh_inner(&mut self, immediate: bool, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::Release);
        self.cancel = Arc::new(AtomicBool::new(false));
        self.debounce = None;
        self.loading = false;
        self.error = None;
        self.truncated = false;
        let options = self.options(cx);
        let no_target = options.query.is_empty()
            || (self.scope == Scope::Project && (self.cwd.is_empty() || self.cwd == "~"))
            || (self.scope == Scope::File && self.file.is_none());
        if no_target {
            self.results.clear();
            self.file_count = 0;
            self.selected = 0;
            self.preview = None;
            self.preview_task = None;
            self.list_scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
            return;
        }
        if immediate {
            self.start(options, cx);
            return;
        }
        let check = self.cancel.clone();
        self.debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(DEBOUNCE_MS))
                .await;
            if !check.load(Ordering::Acquire) {
                let _ = this.update(cx, |this, cx| this.start(options, cx));
            }
        }));
        cx.notify();
    }

    fn start(&mut self, options: SearchOptions, cx: &mut Context<Self>) {
        self.loading = true;
        let flag = self.cancel.clone();
        let check = flag.clone();
        let scope = self.scope;
        let target_file = self.file.clone();
        let roots = self.search_roots(cx);
        let cwd = self.cwd.clone();

        let work = cx.background_executor().spawn(async move {
            let mut rows = Vec::new();
            let mut files = HashSet::new();
            let mut truncated = false;

            if scope == Scope::File {
                let Some(path) = target_file else {
                    return Ok((rows, 0, false));
                };
                let result =
                    project::search_file(Path::new(&cwd), Path::new(&path), &options, &flag)?;
                let ranges = project::preview_ranges(&result.matches, &options);
                truncated = result.truncated;
                for (source, highlight) in result.matches.into_iter().zip(ranges) {
                    files.insert(source.path.clone());
                    rows.push(ResultRow {
                        project: None,
                        source,
                        highlight,
                    });
                }
                return Ok::<_, String>((rows, files.len(), truncated));
            }

            let several = roots.len() > 1;
            let searches: Vec<SearchOptions> = roots
                .iter()
                .map(|root| SearchOptions {
                    cwd: root.clone(),
                    ..options.clone()
                })
                .collect();
            let searched = project::search_projects(&searches, &flag);
            for (root, (opts, result)) in roots.into_iter().zip(searches.into_iter().zip(searched))
            {
                if flag.load(Ordering::Acquire) {
                    break;
                }
                let result = match result {
                    Ok(result) => result,
                    Err(error) if several => {
                        log::debug!("replace search in {root} failed: {error}");
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                let ranges = project::preview_ranges(&result.matches, &opts);
                truncated |= result.truncated;
                let project = several.then(|| crate::open_projects::project_name(&root));
                for (source, highlight) in result.matches.into_iter().zip(ranges) {
                    files.insert(source.path.clone());
                    rows.push(ResultRow {
                        project: project.clone(),
                        source,
                        highlight,
                    });
                }
            }
            Ok((rows, files.len(), truncated))
        });

        cx.spawn(async move |this, cx| {
            let result = work.await;
            if check.load(Ordering::Acquire) {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                let desired = this.pending_select.take().unwrap_or(0);
                match result {
                    Ok((rows, file_count, truncated)) => {
                        this.results = rows;
                        this.file_count = file_count;
                        this.truncated = truncated;
                        this.selected = if this.results.is_empty() {
                            0
                        } else {
                            desired.min(this.results.len() - 1)
                        };
                    }
                    Err(error) => {
                        this.results.clear();
                        this.file_count = 0;
                        this.selected = 0;
                        this.error = Some(error);
                    }
                }
                if this.results.is_empty() {
                    this.list_scroll.set_offset(point(px(0.), px(0.)));
                } else {
                    this.list_scroll.scroll_to_item(this.selected);
                }
                this.update_preview(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.results.is_empty() {
            return;
        }
        let next = index.min(self.results.len() - 1);
        if self.selected != next {
            self.selected = next;
            self.list_scroll.scroll_to_item(self.selected);
            self.update_preview(cx);
            cx.notify();
        }
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.results.is_empty() {
            return;
        }
        let len = self.results.len() as isize;
        let next = (self.selected as isize + delta).clamp(0, len - 1) as usize;
        self.select(next, cx);
    }

    fn open_selected(&self, cx: &mut Context<Self>) {
        if let Some(row) = self.results.get(self.selected) {
            cx.emit(Event::OpenFile {
                matched: row.source.clone(),
            });
        }
    }

    fn update_preview(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.results.get(self.selected) else {
            self.preview = None;
            self.preview_task = None;
            return;
        };
        let path = row.source.path.clone();
        let relative = row.source.relative.clone();
        let line = row.source.line;
        let query = self.query.read(cx).content.trim().to_owned();
        let case_sensitive = self.case_sensitive;
        let regex = self.regex;
        let work = cx.background_executor().spawn(async move {
            read_preview(&path, &relative, line, &query, case_sensitive, regex)
        });
        self.preview_task = Some(cx.spawn(async move |this, cx| {
            let preview = work.await;
            let _ = this.update(cx, |this, cx| {
                let offset_rows =
                    preview.line.saturating_sub(preview.first).saturating_sub(4) as f32;
                this.preview = Some(preview);
                this.preview_scroll
                    .set_offset(point(px(0.), px(-(offset_rows * PREVIEW_ROW_HEIGHT))));
                cx.notify();
            });
        }));
    }

    fn replace_selected(&mut self, cx: &mut Context<Self>) {
        if self.replacing {
            return;
        }
        let Some(row) = self.results.get(self.selected) else {
            return;
        };
        let options = self.options(cx);
        if options.query.is_empty() {
            return;
        }
        let target = ReplaceTarget::Line {
            path: row.source.path.clone(),
            line: row.source.line,
        };
        let searches = self.searches_for_roots(cx);
        let replacement = self.replacement.read(cx).content.to_string();
        let skip = self.unsaved.clone();
        // Keep the same slot index so the next remaining result is selected
        // once the replaced line drops out of the refreshed list.
        let keep_index = self.selected;
        self.replacing = true;
        self.error = None;
        self.replace_report = None;
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            project::replace_in_projects(
                &searches,
                &replacement,
                &target,
                &skip,
                &AtomicBool::new(false),
            )
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.pending_select = Some(keep_index);
                this.finish_replace(result, cx);
            });
        })
        .detach();
    }

    fn request_replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.replacing {
            return;
        }
        let options = self.options(cx);
        if options.query.is_empty() {
            return;
        }
        let target = match self.scope {
            Scope::Project => {
                if self.cwd.is_empty() || self.cwd == "~" {
                    return;
                }
                ReplaceTarget::All
            }
            Scope::File => {
                let Some(path) = self.file.clone() else {
                    return;
                };
                ReplaceTarget::File(path)
            }
        };
        let searches = self.searches_for_roots(cx);
        let replacement = self.replacement.read(cx).content.to_string();
        let skip = self.unsaved.clone();
        self.replacing = true;
        self.error = None;
        self.replace_report = None;
        cx.notify();

        let count_searches = searches.clone();
        let count_replacement = replacement.clone();
        let count_target = target.clone();
        let count_skip = skip.clone();
        let count_work = cx.background_executor().spawn(async move {
            project::count_replacements(
                &count_searches,
                &count_replacement,
                &count_target,
                &count_skip,
                &AtomicBool::new(false),
            )
        });
        cx.spawn_in(window, async move |this, cx| {
            let counted = match count_work.await {
                Ok(report) => report,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        this.replacing = false;
                        this.error = Some(error);
                        cx.notify();
                    });
                    return;
                }
            };
            if counted.matches == 0 {
                let _ = this.update(cx, |this, cx| {
                    this.replacing = false;
                    if !counted.skipped.is_empty() {
                        this.replace_report = Some(counted);
                    }
                    cx.notify();
                });
                return;
            }
            let message = format!(
                "Replace {} match{} in {} file{}?",
                counted.matches,
                if counted.matches == 1 { "" } else { "es" },
                counted.files,
                if counted.files == 1 { "" } else { "s" },
            );
            let detail = (!counted.skipped.is_empty()).then(|| {
                format!(
                    "{} file{} with unsaved edits or unsupported content will be skipped.",
                    counted.skipped.len(),
                    if counted.skipped.len() == 1 { "" } else { "s" },
                )
            });
            let answer = cx.update(|window, cx| {
                window.prompt(
                    PromptLevel::Warning,
                    &message,
                    detail.as_deref(),
                    &["Replace", "Cancel"],
                    cx,
                )
            });
            let Ok(answer) = answer else {
                let _ = this.update(cx, |this, cx| {
                    this.replacing = false;
                    cx.notify();
                });
                return;
            };
            if !matches!(answer.await, Ok(0)) {
                let _ = this.update(cx, |this, cx| {
                    this.replacing = false;
                    cx.notify();
                });
                return;
            }
            let replace_work = cx.background_executor().spawn(async move {
                project::replace_in_projects(
                    &searches,
                    &replacement,
                    &target,
                    &skip,
                    &AtomicBool::new(false),
                )
            });
            let result = replace_work.await;
            let _ = this.update(cx, |this, cx| {
                this.pending_select = Some(0);
                this.finish_replace(result, cx);
            });
        })
        .detach();
    }

    fn finish_replace(&mut self, result: Result<ReplaceReport, String>, cx: &mut Context<Self>) {
        self.replacing = false;
        match result {
            Ok(report) => {
                self.replace_report = Some(report);
                self.refresh_inner(true, cx);
            }
            Err(error) => {
                self.error = Some(error);
                cx.notify();
            }
        }
    }

    fn format_replace_status(report: &ReplaceReport) -> (String, Option<(String, String)>) {
        let replaced = if report.matches == 0 {
            "Nothing to replace".to_owned()
        } else {
            format!(
                "Replaced {} match{} in {} file{}",
                report.matches,
                if report.matches == 1 { "" } else { "es" },
                report.files,
                if report.files == 1 { "" } else { "s" },
            )
        };
        let skipped = (!report.skipped.is_empty()).then(|| {
            let label = format!(
                "{} file{} skipped",
                report.skipped.len(),
                if report.skipped.len() == 1 { "" } else { "s" },
            );
            let mut details = report
                .skipped
                .iter()
                .take(20)
                .map(|item| format!("{}: {}", item.relative, item.reason.description()))
                .collect::<Vec<_>>()
                .join("\n");
            if report.skipped.len() > 20 {
                details.push_str(&format!("\n… and {} more", report.skipped.len() - 20));
            }
            (label, details)
        });
        (replaced, skipped)
    }

    fn cycle_field_focus(&self, backwards: bool, window: &mut Window, cx: &mut App) {
        let mut fields = vec![&self.query, &self.replacement];
        if self.scope == Scope::Project {
            fields.push(&self.include);
            fields.push(&self.exclude);
        }
        let current = fields
            .iter()
            .position(|input| input.focus_handle(cx).is_focused(window));
        let next = match current {
            Some(ix) if backwards => (ix + fields.len() - 1) % fields.len(),
            Some(ix) => (ix + 1) % fields.len(),
            None => 0,
        };
        window.focus(&fields[next].focus_handle(cx), cx);
    }

    fn flag_button(
        id: &'static str,
        label: &'static str,
        glyph: &'static str,
        active: bool,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(label)
            .aria_selected(active)
            .tooltip(tip(label))
            .size(px(24.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .cursor_pointer()
            .when(active, |d| d.bg(accent(0.18)))
            .hover(|s| s.bg(content(0.08)))
            .child(icon(glyph, 14.).text_color(if active { accent_color() } else { content(0.5) }))
    }

    fn preview_element(&self) -> AnyElement {
        let Some(preview) = self.preview.as_ref() else {
            return div()
                .id("replace-in-files-preview")
                .h(px(PREVIEW_HEIGHT))
                .flex_shrink_0()
                .border_t_1()
                .border_color(stroke())
                .bg(content(0.02))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .text_color(content(0.35))
                .child(if self.results.is_empty() {
                    "No file selected"
                } else {
                    "Loading preview…"
                })
                .into_any_element();
        };
        let body: AnyElement = if let Some(error) = &preview.error {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .text_color(content(0.4))
                .child(error.clone())
                .into_any_element()
        } else {
            let gutter = (preview.first as usize + preview.lines.len())
                .to_string()
                .len();
            div()
                .id("replace-in-files-preview-lines")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.preview_scroll)
                .py(px(6.))
                .font_family(crate::fonts::mono())
                .text_size(px(11.5))
                .line_height(px(PREVIEW_ROW_HEIGHT))
                .children(preview.lines.iter().enumerate().map(|(i, text)| {
                    let number = preview.first + i as u32;
                    let current = number == preview.line;
                    let ranges = preview.ranges.get(i).map(Vec::as_slice).unwrap_or_default();
                    let styled =
                        StyledText::new(text.clone()).with_highlights(ranges.iter().map(|range| {
                            (
                                range.clone(),
                                HighlightStyle {
                                    background_color: Some(accent(0.35)),
                                    color: Some(content(1.)),
                                    ..Default::default()
                                },
                            )
                        }));
                    div()
                        .flex()
                        .w_full()
                        .when(current, |d| d.bg(accent(0.14)))
                        .child(
                            div()
                                .flex_shrink_0()
                                .w(px(8. * gutter as f32 + 18.))
                                .pr(px(10.))
                                .text_right()
                                .font_features(tabular())
                                .text_color(content(if current { 0.75 } else { 0.3 }))
                                .child(number.to_string()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_color(content(0.84))
                                .child(styled),
                        )
                }))
                .into_any_element()
        };
        div()
            .id("replace-in-files-preview")
            .h(px(PREVIEW_HEIGHT))
            .flex_shrink_0()
            .border_t_1()
            .border_color(stroke())
            .bg(content(0.02))
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(30.))
                    .flex_shrink_0()
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(content(0.06))
                    .text_size(px(11.5))
                    .child(file_type_icon(&preview.file_name, false, false, 14.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(content(0.85))
                            .child(preview.file_name.clone()),
                    )
                    .when(!preview.folder.is_empty(), |d| {
                        d.child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_color(content(0.4))
                                .child(preview.folder.clone()),
                        )
                    })
                    .when(preview.folder.is_empty(), |d| d.child(div().flex_1()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_features(tabular())
                            .text_color(content(0.4))
                            .child(format!("Line {}", preview.line)),
                    ),
            )
            .child(body)
            .into_any_element()
    }
}

fn read_preview(
    path: &str,
    relative: &str,
    line: u32,
    query: &str,
    case_sensitive: bool,
    regex: bool,
) -> FilePreview {
    let file_name = Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| relative.to_owned());
    let folder = relative
        .rsplit_once('/')
        .map(|(dir, _)| dir.to_owned())
        .unwrap_or_default();
    let fail = |error: &str| FilePreview {
        file_name: file_name.clone(),
        folder: folder.clone(),
        line,
        first: 1,
        lines: Vec::new(),
        ranges: Vec::new(),
        error: Some(error.to_owned().into()),
    };
    let Ok(meta) = std::fs::metadata(path) else {
        return fail("File not found");
    };
    if meta.len() > PREVIEW_BYTES {
        return fail("File too large to preview");
    }
    let Ok(bytes) = std::fs::read(path) else {
        return fail("Could not read the file");
    };
    if bytes.iter().take(8000).any(|b| *b == 0) {
        return fail("Binary file");
    }
    let text = String::from_utf8_lossy(&bytes);
    let first = line.saturating_sub(PREVIEW_LINES / 3).max(1);
    let lines: Vec<SharedString> = text
        .lines()
        .skip(first as usize - 1)
        .take(PREVIEW_LINES as usize)
        .map(|l| {
            let l = l.replace('\t', "    ");
            if l.chars().count() > PREVIEW_LINE_CHARS {
                let cut: String = l.chars().take(PREVIEW_LINE_CHARS).collect();
                format!("{cut}…").into()
            } else {
                l.into()
            }
        })
        .collect();
    let ranges = lines
        .iter()
        .map(|l| {
            if query.is_empty() {
                Vec::new()
            } else {
                fast::match_ranges(l, query, case_sensitive, regex)
            }
        })
        .collect();
    FilePreview {
        file_name,
        folder,
        line,
        first,
        lines,
        ranges,
        error: None,
    }
}

impl Render for ReplaceInFilesDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query_text = self.query.read(cx).content.clone();
        let replacement_text = self.replacement.read(cx).content.clone();
        let typed = !query_text.trim().is_empty();
        let open_projects = crate::open_projects::local_projects(cx, Some(&self.cwd));
        let several_projects = open_projects.len() > 1;

        // Header match count.
        let header_count = if self.loading {
            "Searching…".to_owned()
        } else if !typed {
            String::new()
        } else if self.results.is_empty() {
            "0 matches".to_owned()
        } else {
            let count = self.results.len();
            format!(
                "{}{} match{} in {} file{}",
                count,
                if self.truncated { "+" } else { "" },
                if count == 1 && !self.truncated {
                    ""
                } else {
                    "es"
                },
                self.file_count,
                if self.file_count == 1 { "" } else { "s" },
            )
        };

        // Footer status text.
        let mut skipped_note: Option<(String, String)> = None;
        let footer_status = if self.replacing {
            Some("Replacing…".to_owned())
        } else if let Some(error) = &self.error {
            Some(error.clone())
        } else if let Some(report) = &self.replace_report {
            let (text, skipped) = Self::format_replace_status(report);
            skipped_note = skipped;
            Some(text)
        } else {
            None
        };

        let file_tab_label = self.file.as_deref().map(|path| {
            let name = Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_owned());
            format!("This File ({name})")
        });

        let selected = self.selected;
        let result_rows: Vec<AnyElement> = self
            .results
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let active = index == selected;
                let preview = StyledText::new(row.source.preview.trim_end().to_owned())
                    .with_highlights(row.highlight.clone().map(|range| {
                        (
                            range,
                            HighlightStyle {
                                background_color: Some(accent(0.35)),
                                color: Some(content(1.)),
                                ..Default::default()
                            },
                        )
                    }));
                div()
                    .id(("replace-in-files-result", index))
                    .debug_selector(move || format!("replace-in-files-result-{index}"))
                    .role(Role::Button)
                    .aria_selected(active)
                    .w_full()
                    .h(px(26.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .cursor_pointer()
                    .when(active, |d| d.bg(accent(0.16)))
                    .when(!active, |d| d.hover(|s| s.bg(content(0.05))))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .font_family(crate::fonts::mono())
                            .text_size(px(11.5))
                            .text_color(content(if active { 0.96 } else { 0.82 }))
                            .child(preview),
                    )
                    .when_some(row.project.clone(), |d, project| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .max_w(px(110.))
                                .truncate()
                                .rounded(px(4.))
                                .bg(content(0.07))
                                .px(px(5.))
                                .py(px(1.))
                                .text_size(px(10.))
                                .text_color(content(0.55))
                                .child(project),
                        )
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .max_w(px(240.))
                            .truncate()
                            .text_size(px(11.))
                            .text_color(content(0.45))
                            .child(row.source.relative.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .min_w(px(34.))
                            .text_right()
                            .font_family(crate::fonts::mono())
                            .font_features(tabular())
                            .text_size(px(11.))
                            .text_color(content(0.38))
                            .child(format!(":{}", row.source.line)),
                    )
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        this.select(index, cx);
                        if event.click_count() >= 2 {
                            this.open_selected(cx);
                        }
                    }))
                    .into_any_element()
            })
            .collect();

        let can_replace_one = !self.results.is_empty() && !self.replacing;
        let can_replace_all = typed && !self.replacing;
        let scope = self.scope;

        let scope_tab = |id: &'static str, label: String, target: Scope, cx: &mut Context<Self>| {
            let on = scope == target;
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .role(Role::Tab)
                .aria_selected(on)
                .h(px(26.))
                .px(px(10.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_size(px(11.5))
                .text_color(content(if on { 0.95 } else { 0.55 }))
                .when(on, |d| d.bg(content(0.11)))
                .when(!on, |d| d.hover(|s| s.bg(content(0.06))))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.set_scope(target, cx)))
        };

        div()
            .id("replace-in-files-modal")
            .key_context("ReplaceInFiles")
            .debug_selector(|| "replace-in-files-modal".into())
            .role(Role::Dialog)
            .aria_label("Replace in Files")
            .w_full()
            .flex()
            .flex_col()
            .text_color(content(1.))
            .capture_action(cx.listener(|this, _: &input::Down, _, cx| {
                this.step(1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &input::Up, _, cx| {
                this.step(-1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &input::Submit, _, cx| {
                if !this.is_composing(cx) {
                    this.open_selected(cx);
                    cx.stop_propagation();
                } else {
                    cx.propagate();
                }
            }))
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let k = &event.keystroke;
                let m = &k.modifiers;
                let platform = if cfg!(target_os = "macos") {
                    m.platform
                } else {
                    m.control
                };
                if k.key == "tab" && !m.platform && !m.control && !m.alt {
                    this.cycle_field_focus(m.shift, window, cx);
                    cx.stop_propagation();
                } else if m.alt && !platform && !m.shift {
                    match k.key.as_str() {
                        "c" => {
                            this.case_sensitive = !this.case_sensitive;
                            this.refresh(cx);
                            cx.stop_propagation();
                        }
                        "w" => {
                            this.whole_word = !this.whole_word;
                            this.refresh(cx);
                            cx.stop_propagation();
                        }
                        "r" => {
                            this.regex = !this.regex;
                            this.refresh(cx);
                            cx.stop_propagation();
                        }
                        _ => {}
                    }
                } else if k.key == "pagedown" || k.key == "pageup" {
                    this.step(if k.key == "pagedown" { 8 } else { -8 }, cx);
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &crate::shell::DismissMenu, _, cx| {
                if !this.is_composing(cx) {
                    cx.emit(Event::Close);
                }
                cx.stop_propagation();
            }))
            .on_action(
                cx.listener(|this, _: &crate::shell::FocusNext, window, cx| {
                    this.cycle_field_focus(false, window, cx);
                    cx.stop_propagation();
                }),
            )
            .on_action(
                cx.listener(|this, _: &crate::shell::FocusPrevious, window, cx| {
                    this.cycle_field_focus(true, window, cx);
                    cx.stop_propagation();
                }),
            )
            // 1. Header
            .child(
                div()
                    .h(px(40.))
                    .flex_shrink_0()
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .border_b_1()
                    .border_color(stroke())
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Replace in Files"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(11.5))
                            .font_features(tabular())
                            .text_color(content(0.45))
                            .child(header_count),
                    )
                    .when(self.loading, |d| {
                        d.child(spinner("replace-in-files-spinner", "loader", 13.))
                    })
                    .child(
                        div()
                            .id("replace-in-files-close")
                            .role(Role::Button)
                            .aria_label("Close")
                            .tooltip(tip("Close (Esc)"))
                            .size(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(5.))
                            .cursor_pointer()
                            .hover(|s| s.bg(content(0.08)))
                            .child(icon("x", 14.).text_color(content(0.5)))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Close))),
                    ),
            )
            // 2 & 3. Search and Replace fields
            .child(
                div()
                    .flex_shrink_0()
                    .px(px(14.))
                    .py(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(stroke())
                    // Search field
                    .child(
                        div()
                            .id("replace-in-files-query")
                            .debug_selector(|| "replace-in-files-query".into())
                            .h(px(34.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded(px(7.))
                            .border_1()
                            .border_color(content(0.1))
                            .bg(content(0.04))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, w, cx| {
                                    w.focus(&this.query.focus_handle(cx), cx)
                                }),
                            )
                            .child(icon("search", 14.).text_color(content(0.4)))
                            .child(div().min_w_0().flex_1().child(self.query.clone()))
                            .when(!query_text.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("replace-in-files-clear-query")
                                        .role(Role::Button)
                                        .aria_label("Clear search")
                                        .tooltip(tip("Clear search"))
                                        .size(px(22.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(content(0.08)))
                                        .child(icon("x", 12.).text_color(content(0.45)))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.query
                                                .update(cx, |i, cx| i.set_text(String::new(), cx));
                                            window.focus(&this.query.focus_handle(cx), cx);
                                        })),
                                )
                            })
                            .child(
                                Self::flag_button(
                                    "replace-in-files-case",
                                    "Match case (⌥C)",
                                    "case-sensitive",
                                    self.case_sensitive,
                                )
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.case_sensitive = !this.case_sensitive;
                                        this.refresh(cx);
                                    },
                                )),
                            )
                            .child(
                                Self::flag_button(
                                    "replace-in-files-word",
                                    "Match whole word (⌥W)",
                                    "whole-word",
                                    self.whole_word,
                                )
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.whole_word = !this.whole_word;
                                        this.refresh(cx);
                                    },
                                )),
                            )
                            .child(
                                Self::flag_button(
                                    "replace-in-files-regex",
                                    "Use regular expression (⌥R)",
                                    "regex",
                                    self.regex,
                                )
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.regex = !this.regex;
                                        this.refresh(cx);
                                    },
                                )),
                            ),
                    )
                    // Replace field
                    .child(
                        div()
                            .id("replace-in-files-replacement")
                            .debug_selector(|| "replace-in-files-replacement".into())
                            .h(px(34.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded(px(7.))
                            .border_1()
                            .border_color(content(0.1))
                            .bg(content(0.04))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, w, cx| {
                                    w.focus(&this.replacement.focus_handle(cx), cx)
                                }),
                            )
                            .child(icon("pencil-edit", 14.).text_color(content(0.4)))
                            .child(div().min_w_0().flex_1().child(self.replacement.clone()))
                            .when(!replacement_text.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("replace-in-files-clear-replacement")
                                        .role(Role::Button)
                                        .aria_label("Clear replacement")
                                        .tooltip(tip("Clear replacement"))
                                        .size(px(22.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(content(0.08)))
                                        .child(icon("x", 12.).text_color(content(0.45)))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.replacement
                                                .update(cx, |i, cx| i.set_text(String::new(), cx));
                                            window.focus(&this.replacement.focus_handle(cx), cx);
                                        })),
                                )
                            }),
                    )
                    // 4. Scope row
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.))
                                    .p(px(2.))
                                    .rounded(px(7.))
                                    .bg(content(0.04))
                                    .border_1()
                                    .border_color(content(0.07))
                                    .child(scope_tab(
                                        "replace-in-files-scope-project",
                                        "In Project".into(),
                                        Scope::Project,
                                        cx,
                                    ))
                                    .when_some(file_tab_label, |d, label| {
                                        d.child(scope_tab(
                                            "replace-in-files-scope-file",
                                            label,
                                            Scope::File,
                                            cx,
                                        ))
                                    }),
                            )
                            .when(self.scope == Scope::Project && several_projects, |d| {
                                d.child(
                                    crate::open_projects::toggle(
                                        "replace-in-files-all-projects",
                                        self.all_projects,
                                        if self.all_projects {
                                            open_projects.len()
                                        } else {
                                            0
                                        },
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.set_all_projects(!this.all_projects, cx)
                                        },
                                    )),
                                )
                            })
                            .when(self.scope == Scope::Project, |d| {
                                d.child(
                                    div()
                                        .flex_1()
                                        .min_w(px(140.))
                                        .h(px(28.))
                                        .px(px(8.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(6.))
                                        .border_1()
                                        .border_color(content(0.08))
                                        .bg(content(0.04))
                                        .child(
                                            div().min_w_0().flex_1().child(self.include.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(140.))
                                        .h(px(28.))
                                        .px(px(8.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(6.))
                                        .border_1()
                                        .border_color(content(0.08))
                                        .bg(content(0.04))
                                        .child(
                                            div().min_w_0().flex_1().child(self.exclude.clone()),
                                        ),
                                )
                            }),
                    ),
            )
            // 5. Results list
            .child(
                div()
                    .id("replace-in-files-results")
                    .debug_selector(|| "replace-in-files-results".into())
                    .h(px(LIST_HEIGHT))
                    .flex_shrink_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.list_scroll)
                    .flex()
                    .flex_col()
                    .py(px(4.))
                    .when(result_rows.is_empty(), |d| {
                        let msg = if self.loading {
                            "Searching…"
                        } else if let Some(error) = &self.error {
                            error.as_str()
                        } else if !typed {
                            "Type to search and replace across files"
                        } else {
                            "No matches"
                        };
                        d.child(
                            div()
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(12.))
                                .text_color(if self.error.is_some() {
                                    rgb(RED_400).into()
                                } else {
                                    content(0.4)
                                })
                                .child(msg.to_owned()),
                        )
                    })
                    .children(result_rows),
            )
            // 6. Preview of selected file
            .child(self.preview_element())
            // 7. Footer
            .child(
                div()
                    .min_h(px(46.))
                    .flex_shrink_0()
                    .px(px(14.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(stroke())
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .id("replace-in-files-open-panel")
                            .debug_selector(|| "replace-in-files-open-panel".into())
                            .role(Role::Button)
                            .h(px(28.))
                            .px(px(10.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(content(0.12))
                            .bg(content(0.04))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(12.))
                            .text_color(content(0.8))
                            .hover(|s| s.bg(content(0.09)).text_color(content(1.)))
                            .child("Open in Find Window")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let query = this.query.read(cx).content.trim().to_owned();
                                cx.emit(Event::OpenInFindWindow(query));
                            })),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(11.5))
                            .text_color(if self.error.is_some() {
                                rgb(RED_400).into()
                            } else {
                                content(0.55)
                            })
                            .when(self.replacing, |d| {
                                d.child(spinner("replace-in-files-work-spinner", "loader", 12.))
                            })
                            .when_some(footer_status, |d, text| d.child(text))
                            .when_some(skipped_note, |d, (label, details)| {
                                d.child("·").child(
                                    div()
                                        .id("replace-in-files-skipped")
                                        .debug_selector(|| "replace-in-files-skipped".into())
                                        .text_color(content(0.7))
                                        .tooltip(tip(details))
                                        .child(label),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id("replace-in-files-replace-all")
                            .debug_selector(|| "replace-in-files-replace-all".into())
                            .role(Role::Button)
                            .h(px(28.))
                            .px(px(12.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(content(if can_replace_all { 0.14 } else { 0.06 }))
                            .bg(content(if can_replace_all { 0.06 } else { 0.02 }))
                            .flex()
                            .items_center()
                            .text_size(px(12.))
                            .text_color(content(if can_replace_all { 0.9 } else { 0.3 }))
                            .when(can_replace_all, |d| {
                                d.cursor_pointer()
                                    .hover(|s| s.bg(content(0.12)).text_color(content(1.)))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.request_replace_all(window, cx);
                                    }))
                            })
                            .child("Replace All"),
                    )
                    .child(
                        div()
                            .id("replace-in-files-replace")
                            .debug_selector(|| "replace-in-files-replace".into())
                            .role(Role::Button)
                            .h(px(28.))
                            .px(px(14.))
                            .rounded(px(6.))
                            .bg(if can_replace_one {
                                accent_color()
                            } else {
                                accent(0.25)
                            })
                            .flex()
                            .items_center()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if can_replace_one {
                                white(1.)
                            } else {
                                white(0.45)
                            })
                            .when(can_replace_one, |d| {
                                d.cursor_pointer()
                                    .hover(|s| s.opacity(0.9))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.replace_selected(cx);
                                    }))
                            })
                            .child("Replace"),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    fn settle(
        cx: &mut TestAppContext,
        dialog: &Entity<ReplaceInFilesDialog>,
        done: &dyn Fn(&ReplaceInFilesDialog) -> bool,
    ) {
        for _ in 0..300 {
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
            if cx.update(|cx| done(dialog.read(cx))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("replace dialog never settled");
    }

    #[gpui::test]
    fn replace_all_prompts_rewrites_files_and_refreshes_results_to_empty(cx: &mut TestAppContext) {
        cx.update(input::bind);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("application/api")).unwrap();
        std::fs::write(
            root.join("application/api/users.py"),
            "call('company_identity_management/create_user')\n",
        )
        .unwrap();
        std::fs::write(
            root.join("routes.json"),
            "\"company_identity_management/create_user\"\n\"company_identity_management/create_user\"\n",
        )
        .unwrap();
        std::fs::write(
            root.join("notes.txt"),
            "company_identity_management/create_user\n",
        )
        .unwrap();

        let cwd = root.to_string_lossy().into_owned();
        let window = cx.update(|cx| {
            let bounds = gpui::Bounds::new(point(px(0.), px(0.)), gpui::size(px(960.), px(760.)));
            cx.open_window(
                gpui::WindowOptions {
                    window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|cx| {
                        ReplaceInFilesDialog::new(
                            cwd.clone(),
                            None,
                            String::new(),
                            HashSet::new(),
                            cx,
                        )
                    })
                },
            )
            .unwrap()
        });
        let dialog = window.root(cx).unwrap();
        window
            .update(cx, |d, _, cx| {
                assert_eq!(d.scope, Scope::Project);
                d.query.update(cx, |i, cx| {
                    i.set_text("company_identity_management/create_user".into(), cx)
                });
                d.replacement.update(cx, |i, cx| {
                    i.set_text("company_identity_management/add_user".into(), cx)
                });
                d.include
                    .update(cx, |i, cx| i.set_text("application/api, *.json".into(), cx));
            })
            .unwrap();
        settle(cx, &dialog, &|d| !d.loading && d.results.len() == 3);
        cx.update(|cx| {
            let d = dialog.read(cx);
            assert_eq!(d.file_count, 2);
            assert!(d.preview.is_some());
        });

        // Cancelling the prompt leaves files untouched.
        window
            .update(cx, |d, w, cx| d.request_replace_all(w, cx))
            .unwrap();
        for _ in 0..100 {
            cx.run_until_parked();
            if cx.has_pending_prompt() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(cx.has_pending_prompt());
        assert_eq!(
            cx.pending_prompt().unwrap().0,
            "Replace 3 matches in 2 files?"
        );
        cx.simulate_prompt_answer("Cancel");
        settle(cx, &dialog, &|d| !d.replacing);
        assert!(
            std::fs::read_to_string(root.join("application/api/users.py"))
                .unwrap()
                .contains("create_user")
        );

        // Answering Replace rewrites matching files and refreshes results to empty.
        window
            .update(cx, |d, w, cx| d.request_replace_all(w, cx))
            .unwrap();
        for _ in 0..100 {
            cx.run_until_parked();
            if cx.has_pending_prompt() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Replace");
        settle(cx, &dialog, &|d| {
            !d.replacing && !d.loading && d.replace_report.is_some() && d.results.is_empty()
        });
        assert_eq!(
            std::fs::read_to_string(root.join("application/api/users.py")).unwrap(),
            "call('company_identity_management/add_user')\n"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("routes.json")).unwrap(),
            "\"company_identity_management/add_user\"\n\"company_identity_management/add_user\"\n"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("notes.txt")).unwrap(),
            "company_identity_management/create_user\n",
            "file outside include filter stays untouched"
        );
        cx.update(|cx| {
            let report = dialog.read(cx).replace_report.as_ref().unwrap();
            assert_eq!((report.matches, report.files), (3, 2));
            assert!(report.skipped.is_empty());
        });
    }

    #[gpui::test]
    fn replace_changes_only_selected_line_and_skips_unsaved_files(cx: &mut TestAppContext) {
        cx.update(input::bind);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let file = root.join("lines.txt");
        let dirty = root.join("dirty.txt");
        std::fs::write(&file, "needle one\nneedle two\nneedle three\n").unwrap();
        std::fs::write(&dirty, "needle draft\n").unwrap();

        let cwd = root.to_string_lossy().into_owned();
        let dirty_path = dirty.to_string_lossy().into_owned();
        let window = cx.update(|cx| {
            let bounds = gpui::Bounds::new(point(px(0.), px(0.)), gpui::size(px(960.), px(760.)));
            cx.open_window(
                gpui::WindowOptions {
                    window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|cx| {
                        ReplaceInFilesDialog::new(
                            cwd.clone(),
                            None,
                            "needle".into(),
                            HashSet::from([dirty_path.clone()]),
                            cx,
                        )
                    })
                },
            )
            .unwrap()
        });
        let dialog = window.root(cx).unwrap();
        window
            .update(cx, |d, _, cx| {
                d.replacement
                    .update(cx, |i, cx| i.set_text("changed".into(), cx));
            })
            .unwrap();
        settle(cx, &dialog, &|d| !d.loading && d.results.len() == 4);

        // Results sorted by relative path: 0 is dirty.txt:1, 1 is lines.txt:1, 2 is lines.txt:2, 3 is lines.txt:3.
        window
            .update(cx, |d, _, cx| {
                d.select(2, cx);
                d.replace_selected(cx);
            })
            .unwrap();
        assert!(
            !cx.has_pending_prompt(),
            "single-line Replace does not prompt"
        );
        settle(cx, &dialog, &|d| {
            !d.replacing && !d.loading && d.results.len() == 3
        });
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "needle one\nchanged two\nneedle three\n"
        );
        cx.update(|cx| {
            let d = dialog.read(cx);
            // Selection stays on slot 2 (now lines.txt:3).
            assert_eq!(d.selected, 2);
            assert_eq!(d.results[2].source.line, 3);
        });

        // Replacing the dirty file skips it and formats "Nothing to replace" + "1 file skipped".
        window
            .update(cx, |d, _, cx| {
                d.select(0, cx);
                d.replace_selected(cx);
            })
            .unwrap();
        settle(cx, &dialog, &|d| {
            !d.replacing
                && !d.loading
                && d.replace_report
                    .as_ref()
                    .is_some_and(|r| r.skipped.len() == 1)
        });
        assert_eq!(std::fs::read_to_string(&dirty).unwrap(), "needle draft\n");
        cx.update(|cx| {
            let report = dialog.read(cx).replace_report.as_ref().unwrap();
            let (status, skipped) = ReplaceInFilesDialog::format_replace_status(report);
            assert_eq!(status, "Nothing to replace");
            assert_eq!(skipped.unwrap().0, "1 file skipped");
        });
    }

    #[gpui::test]
    fn this_file_scope_searches_and_replaces_only_that_file(cx: &mut TestAppContext) {
        cx.update(input::bind);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let target = root.join("target.rs");
        let sibling = root.join("other.rs");
        std::fs::write(&target, "let foo = 1;\nlet bar = foo;\n").unwrap();
        std::fs::write(&sibling, "let foo = 2;\n").unwrap();

        let cwd = root.to_string_lossy().into_owned();
        let target_path = target.to_string_lossy().into_owned();
        let window = cx.update(|cx| {
            let bounds = gpui::Bounds::new(point(px(0.), px(0.)), gpui::size(px(960.), px(760.)));
            cx.open_window(
                gpui::WindowOptions {
                    window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|cx| {
                        ReplaceInFilesDialog::new(
                            cwd.clone(),
                            Some(target_path.clone()),
                            "foo".into(),
                            HashSet::new(),
                            cx,
                        )
                    })
                },
            )
            .unwrap()
        });
        let dialog = window.root(cx).unwrap();
        settle(cx, &dialog, &|d| !d.loading && d.results.len() == 2);
        cx.update(|cx| {
            let d = dialog.read(cx);
            assert_eq!(d.scope, Scope::File);
            assert!(d.results.iter().all(|r| r.source.path == target_path));
        });

        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        assert!(visual.debug_bounds("replace-in-files-modal").is_some());
        assert!(visual.debug_bounds("replace-in-files-query").is_some());
        assert!(
            visual
                .debug_bounds("replace-in-files-replacement")
                .is_some()
        );
        assert!(
            visual
                .debug_bounds("replace-in-files-scope-project")
                .is_some()
        );
        assert!(visual.debug_bounds("replace-in-files-scope-file").is_some());
        assert!(visual.debug_bounds("replace-in-files-result-0").is_some());
        assert!(visual.debug_bounds("replace-in-files-replace").is_some());
        assert!(
            visual
                .debug_bounds("replace-in-files-replace-all")
                .is_some()
        );

        // Replace All in This File scope rewrites only target.rs.
        window
            .update(visual, |d, w, cx| {
                d.replacement
                    .update(cx, |i, cx| i.set_text("baz".into(), cx));
                d.request_replace_all(w, cx);
            })
            .unwrap();
        for _ in 0..100 {
            visual.run_until_parked();
            if visual.has_pending_prompt() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            visual.pending_prompt().unwrap().0,
            "Replace 2 matches in 1 file?"
        );
        visual.simulate_prompt_answer("Replace");
        for _ in 0..300 {
            visual.executor().advance_clock(Duration::from_millis(100));
            visual.run_until_parked();
            if visual.update(|_, cx| {
                let d = dialog.read(cx);
                !d.replacing && !d.loading && d.results.is_empty()
            }) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "let baz = 1;\nlet bar = baz;\n"
        );
        assert_eq!(
            std::fs::read_to_string(&sibling).unwrap(),
            "let foo = 2;\n",
            "other file stays untouched in This File scope"
        );

        // Switching to In Project finds the remaining match in other.rs.
        window
            .update(visual, |d, _, cx| d.set_scope(Scope::Project, cx))
            .unwrap();
        for _ in 0..300 {
            visual.executor().advance_clock(Duration::from_millis(100));
            visual.run_until_parked();
            if visual.update(|_, cx| {
                let d = dialog.read(cx);
                !d.loading && d.results.len() == 1
            }) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        visual.update(|_, cx| {
            let d = dialog.read(cx);
            assert_eq!(d.results[0].source.relative, "other.rs");
        });
    }

    #[gpui::test]
    fn keyboard_navigation_opens_match_and_escape_closes(cx: &mut TestAppContext) {
        cx.update(input::bind);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("a.txt"), "needle 1\nneedle 2\n").unwrap();
        let cwd = root.to_string_lossy().into_owned();
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));

        let window = cx.update(|cx| {
            let bounds = gpui::Bounds::new(point(px(0.), px(0.)), gpui::size(px(960.), px(760.)));
            cx.open_window(
                gpui::WindowOptions {
                    window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|cx| {
                        ReplaceInFilesDialog::new(
                            cwd.clone(),
                            None,
                            "needle".into(),
                            HashSet::new(),
                            cx,
                        )
                    })
                },
            )
            .unwrap()
        });
        let dialog = window.root(cx).unwrap();
        cx.update(|cx| {
            let events = events.clone();
            cx.subscribe(&dialog, move |_, event: &Event, _| match event {
                Event::Close => events.borrow_mut().push("close".into()),
                Event::OpenFile { matched, .. } => {
                    events
                        .borrow_mut()
                        .push(format!("open:{}:{}", matched.relative, matched.line));
                }
                Event::OpenInFindWindow(q) => events.borrow_mut().push(format!("panel:{q}")),
            })
            .detach();
        });
        settle(cx, &dialog, &|d| !d.loading && d.results.len() == 2);

        window
            .update(cx, |d, w, cx| {
                d.focus(w, cx);
                d.step(1, cx);
                assert_eq!(d.selected, 1);
                d.open_selected(cx);
            })
            .unwrap();
        assert_eq!(events.borrow().as_slice(), ["open:a.txt:2"]);

        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        let panel_btn = visual
            .debug_bounds("replace-in-files-open-panel")
            .expect("Open in Find Window button");
        visual.simulate_click(panel_btn.center(), gpui::Modifiers::default());
        assert_eq!(
            events.borrow().last().map(String::as_str),
            Some("panel:needle")
        );

        visual.dispatch_action(crate::shell::DismissMenu);
        assert_eq!(events.borrow().last().map(String::as_str), Some("close"));
    }
}
