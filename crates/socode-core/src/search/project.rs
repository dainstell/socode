//! Project content search: ripgrep's walker and searcher, in process. Every
//! core reads files at once, `.gitignore` is honoured the way VS Code and
//! ripgrep honour it, and binary files (any NUL byte) are skipped. Files are
//! read through `file_cache`, so a project searched once is searched again
//! from memory.
use grep_matcher::{Captures, Matcher};
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::{
    sinks::{Bytes, Lossy},
    BinaryDetection, SearcherBuilder,
};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use ignore::{WalkBuilder, WalkState};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};

use super::file_cache;
const MAX_MATCHES: usize = 500;
/// The most characters of a matching line kept as its preview.
pub(crate) const PREVIEW_CHARS: usize = 240;
/// How many of those come before the match.
pub(crate) const PREVIEW_LEAD: usize = 60;

/// `line` cut to a window around the match at `column` (1-based, in
/// characters), with … where text was left out. A minified bundle is one
/// line of megabytes; nothing may hand that to the text shaper.
fn clip_preview(line: &str, column: u32) -> String {
    if line.char_indices().nth(PREVIEW_CHARS).is_none() {
        return line.to_owned();
    }
    let at = (column.max(1) as usize - 1).saturating_sub(PREVIEW_LEAD);
    let mut chars = line.char_indices().skip(at);
    let Some((from, _)) = chars.next() else {
        return String::new();
    };
    let to = line[from..]
        .char_indices()
        .nth(PREVIEW_CHARS)
        .map_or(line.len(), |(i, _)| from + i);
    format!(
        "{}{}{}",
        if from > 0 { "…" } else { "" },
        &line[from..to],
        if to < line.len() { "…" } else { "" }
    )
}
/// Files larger than this are not read: dumps, databases and logs, never
/// code anyone searches.
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct SearchOptions {
    pub cwd: String,
    pub query: String,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub whole_word: bool,
    #[serde(default)]
    pub regex: bool,
    pub include: Option<String>,
    pub exclude: Option<String>,
    #[serde(default)]
    pub search_id: String,
    /// Search the files `.gitignore` hides too (dependency and build folders
    /// stay out).
    #[serde(default)]
    pub include_ignored: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SearchMatch {
    pub path: String,
    pub relative: String,
    pub line: u32,
    pub column: u32,
    pub preview: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub matches: Vec<SearchMatch>,
    pub truncated: bool,
}

/// Which files or lines a project replace operates on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplaceTarget {
    /// Every file matched by the search options.
    All,
    /// Every match in this single file path.
    File(String),
    /// Every match on this 1-based line of this single file path.
    Line { path: String, line: u32 },
}

/// Why a file was skipped during a project replace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkipReason {
    UnsavedEdits,
    NotUtf8,
    Binary,
    TooLarge,
    Io(String),
}

impl SkipReason {
    pub fn description(&self) -> String {
        match self {
            Self::UnsavedEdits => "unsaved edits in open editor".into(),
            Self::NotUtf8 => "not valid UTF-8".into(),
            Self::Binary => "binary file".into(),
            Self::TooLarge => "larger than 16 MiB".into(),
            Self::Io(error) => error.clone(),
        }
    }
}

/// One file that could not be replaced and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkippedFile {
    pub path: String,
    pub relative: String,
    pub reason: SkipReason,
}

/// Summary of a replace (or dry-run count) across one or more projects.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReplaceReport {
    pub matches: usize,
    pub files: usize,
    pub skipped: Vec<SkippedFile>,
}

/// Byte ranges for the first highlighted match in each project-search preview.
/// Compile once for the complete result set, away from the UI's paint path.
pub fn preview_ranges(
    matches: &[SearchMatch],
    options: &SearchOptions,
) -> Vec<Option<std::ops::Range<usize>>> {
    let pattern = if options.regex {
        options.query.trim().to_owned()
    } else {
        regex::escape(options.query.trim())
    };
    let matcher = regex::RegexBuilder::new(&pattern)
        .case_insensitive(!options.case_sensitive)
        .build()
        .ok();
    matches
        .iter()
        .map(|m| {
            matcher
                .as_ref()?
                .find(m.preview.trim_end())
                .map(|found| found.range())
        })
        .collect()
}

pub fn search_project(
    root: &Path,
    options: &SearchOptions,
    cancel: &AtomicBool,
) -> Result<SearchResult, String> {
    search_project_streaming(root, options, cancel, &|_| {})
}

/// [`search_project`], calling `found` with each file's matches as soon as
/// that file is searched, from the searching threads, in no particular
/// order. The result returned at the end holds them all, sorted.
pub fn search_project_streaming(
    root: &Path,
    options: &SearchOptions,
    cancel: &AtomicBool,
    found: &(dyn Fn(&[SearchMatch]) + Sync),
) -> Result<SearchResult, String> {
    search_with(root, options, cancel, found, 0)
}

/// A search of one project on `threads` threads (0: as many as the walk
/// chooses for a search that runs alone).
fn search_with(
    root: &Path,
    options: &SearchOptions,
    cancel: &AtomicBool,
    found: &(dyn Fn(&[SearchMatch]) + Sync),
    threads: usize,
) -> Result<SearchResult, String> {
    let expanded = crate::scm::expand_home(root);
    let root = expanded.as_path();
    let query = options.query.trim();
    if query.is_empty() || cancel.load(Ordering::Acquire) || !crate::files::is_indexable_root(root)
    {
        return Ok(SearchResult {
            matches: Vec::new(),
            truncated: false,
        });
    }

    walk_search(root, options, query, cancel, found, threads)
}

/// The most threads searches use together: what a single walk chooses for
/// itself, the cores up to twelve.
fn search_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |cores| cores.get())
        .min(12)
}

/// How `projects` searches share `threads` threads: how many of them run at
/// once, and the threads each of those gets. Together they never use more
/// than `threads`, however many projects there are.
fn share_threads(projects: usize, threads: usize) -> (usize, usize) {
    let threads = threads.max(1);
    let at_once = projects.clamp(1, threads);
    (at_once, threads / at_once)
}

/// Searches several projects, each the folder its options name as `cwd`,
/// and gives their results in the same order. They run side by side and
/// share the threads one search would use: a few projects split them, and
/// more projects than threads wait their turn on one thread each, so many
/// open projects do not start many times the threads the machine has.
pub fn search_projects(
    searches: &[SearchOptions],
    cancel: &AtomicBool,
) -> Vec<Result<SearchResult, String>> {
    let (at_once, threads) = share_threads(searches.len(), search_threads());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results: Vec<Mutex<Option<Result<SearchResult, String>>>> =
        searches.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        let (next, results) = (&next, &results);
        let workers: Vec<_> = (0..at_once.min(searches.len()))
            .map(|_| {
                scope.spawn(move || loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(options) = searches.get(index) else {
                        break;
                    };
                    let result =
                        search_with(Path::new(&options.cwd), options, cancel, &|_| {}, threads);
                    *results[index].lock().unwrap_or_else(|p| p.into_inner()) = Some(result);
                })
            })
            .collect();
        // A search that panicked leaves its result missing; the others'
        // results stay.
        for worker in workers {
            let _ = worker.join();
        }
    });
    results
        .into_iter()
        .map(|result| {
            result
                .into_inner()
                .unwrap_or_else(|p| p.into_inner())
                .unwrap_or_else(|| Err("search failed".into()))
        })
        .collect()
}

/// Reads every file a search of `root` would read into memory, so the first
/// search finds them there. Run it in the background when a search is
/// likely (the search palette opening); a second call for a project already
/// read only lists it again.
pub fn warm_project(root: &Path, include_ignored: bool, cancel: &AtomicBool) {
    let expanded = crate::scm::expand_home(root);
    let root = expanded.as_path();
    if !crate::files::is_indexable_root(root) {
        return;
    }
    // One warm-up per project at a time, and none again soon after one: the
    // palette opens often, and searches keep what they read anyway.
    let key = (root.to_path_buf(), include_ignored);
    {
        let mut warming = WARMING.lock().unwrap_or_else(|p| p.into_inner());
        match warming.get(&key) {
            Some(None) => return,
            Some(Some(done)) if done.elapsed() < WARM_AGAIN_AFTER => return,
            _ => {}
        }
        warming.insert(key.clone(), None);
    }
    walker(root, include_ignored, None)
        .build_parallel()
        .run(|| {
            Box::new(move |entry| {
                if cancel.load(Ordering::Relaxed) {
                    return WalkState::Quit;
                }
                if let Ok(entry) = entry {
                    if let Some(metadata) = searched_file(&entry) {
                        let _ = file_cache::read(entry.path(), &metadata);
                    }
                }
                WalkState::Continue
            })
        });
    let mut warming = WARMING.lock().unwrap_or_else(|p| p.into_inner());
    if cancel.load(Ordering::Relaxed) {
        warming.remove(&key);
    } else {
        warming.insert(key, Some(std::time::Instant::now()));
    }
}

/// Projects being warmed (None) or warmed at a time.
type Warming = HashMap<(PathBuf, bool), Option<std::time::Instant>>;
static WARMING: LazyLock<Mutex<Warming>> = LazyLock::new(Default::default);
const WARM_AGAIN_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

/// Whether the walk goes into a folder. `.git` never; a folder holding a
/// Python environment (`pyvenv.cfg`) never, whatever it is called; and when
/// ignored files are searched too, dependency and build folders stay out by
/// name, since `.gitignore` no longer keeps them out.
fn enters(dir: &Path, include_ignored: bool) -> bool {
    let name = dir.file_name().and_then(|name| name.to_str()).unwrap_or("");
    if name == ".git" || dir.join("pyvenv.cfg").is_file() || crate::files::is_private_dir(dir) {
        return false;
    }
    !(include_ignored && crate::files::skip_walk_dir_name(name))
}

/// The walk over the files a search reads. Folders that `exclude` leaves out
/// are not entered.
fn walker(root: &Path, include_ignored: bool, exclude: Option<Gitignore>) -> WalkBuilder {
    walker_with_limit(root, include_ignored, exclude, Some(MAX_FILE_BYTES))
}

fn walker_with_limit(
    root: &Path,
    include_ignored: bool,
    exclude: Option<Gitignore>,
    max_filesize: Option<u64>,
) -> WalkBuilder {
    let respect = !include_ignored;
    let top = root.to_path_buf();
    let mut walk = WalkBuilder::new(root);
    walk.hidden(false)
        .git_ignore(respect)
        .git_exclude(respect)
        .git_global(respect)
        .ignore(respect)
        .parents(respect)
        // A folder that is not a repository still has its `.gitignore` read.
        .require_git(false)
        .max_filesize(max_filesize)
        .filter_entry(move |entry| {
            if !entry.file_type().is_some_and(|kind| kind.is_dir()) || entry.depth() == 0 {
                return true;
            }
            let excluded = exclude.as_ref().is_some_and(|exclude| {
                (entry.path().strip_prefix(&top)).is_ok_and(|relative| {
                    exclude
                        .matched_path_or_any_parents(relative, true)
                        .is_ignore()
                })
            });
            !excluded && enters(entry.path(), include_ignored)
        });
    walk
}

/// Builds the matcher shared by project search and project replace.
fn build_matcher(options: &SearchOptions, query: &str) -> Result<RegexMatcher, String> {
    RegexMatcherBuilder::new()
        .case_insensitive(!options.case_sensitive)
        .word(options.whole_word)
        .fixed_strings(!options.regex)
        .line_terminator(Some(b'\n'))
        .build(query)
        .map_err(|error| error.to_string())
}

/// The metadata of a walked entry that is a file to search.
fn searched_file(entry: &ignore::DirEntry) -> Option<std::fs::Metadata> {
    if !entry.file_type().is_some_and(|kind| kind.is_file()) || entry.file_name() == ".DS_Store" {
        return None;
    }
    entry.metadata().ok()
}

fn walk_search(
    root: &Path,
    options: &SearchOptions,
    query: &str,
    cancel: &AtomicBool,
    report: &(dyn Fn(&[SearchMatch]) + Sync),
    threads: usize,
) -> Result<SearchResult, String> {
    let matcher = build_matcher(options, query)?;
    let filters = PathFilters::new(&options.include, &options.exclude)?;

    let found = Mutex::new(Vec::new());
    let full = AtomicBool::new(false);
    let (matcher, found, full, filters) = (&matcher, &found, &full, &filters);
    walker(root, options.include_ignored, filters.exclude.clone())
        .threads(threads)
        .build_parallel()
        .run(|| {
            // Binary files never reach the searcher: a NUL byte anywhere
            // marks one (see `file_cache`).
            let mut searcher = SearcherBuilder::new()
                .binary_detection(BinaryDetection::none())
                .line_number(true)
                .build();
            Box::new(move |entry| {
                if cancel.load(Ordering::Relaxed) || full.load(Ordering::Relaxed) {
                    return WalkState::Quit;
                }
                let Ok(entry) = entry else {
                    return WalkState::Continue;
                };
                let Some(metadata) = searched_file(&entry) else {
                    return WalkState::Continue;
                };
                let path = entry.path();
                let Ok(relative) = path.strip_prefix(root) else {
                    return WalkState::Continue;
                };
                if !filters.allow(relative) {
                    return WalkState::Continue;
                }
                let relative = relative.to_string_lossy().replace('\\', "/");
                let Some(file_cache::Contents::Text(text)) = file_cache::read(path, &metadata)
                else {
                    return WalkState::Continue;
                };
                let mut lines: Vec<(u32, u32, String)> = Vec::new();
                let sink = Lossy(|number, line: &str| {
                    let line = line.trim_end_matches(['\n', '\r']);
                    let column = matcher
                        .find(line.as_bytes())
                        .ok()
                        .flatten()
                        .and_then(|found| line.get(..found.start()))
                        .map_or(1, |before| before.chars().count() as u32 + 1);
                    lines.push((number as u32, column, clip_preview(line, column)));
                    Ok(lines.len() < MAX_MATCHES && !cancel.load(Ordering::Relaxed))
                });
                if searcher.search_slice(matcher, &text, sink).is_err() || lines.is_empty() {
                    return WalkState::Continue;
                }
                let shown = crate::scm::path_to_js(path);
                let file: Vec<SearchMatch> = lines
                    .into_iter()
                    .map(|(line, column, preview)| SearchMatch {
                        path: shown.clone(),
                        relative: relative.clone(),
                        line,
                        column,
                        preview,
                    })
                    .collect();
                if !cancel.load(Ordering::Relaxed) {
                    report(&file);
                }
                let mut found = found
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                found.extend(file);
                if found.len() >= MAX_MATCHES {
                    full.store(true, Ordering::Relaxed);
                    return WalkState::Quit;
                }
                WalkState::Continue
            })
        });

    if cancel.load(Ordering::Acquire) {
        return Ok(SearchResult {
            matches: Vec::new(),
            truncated: false,
        });
    }
    let mut matches = std::mem::take(&mut *found.lock().unwrap_or_else(|p| p.into_inner()));
    // Files finish in whatever order the threads reach them; the list reads
    // by path and line.
    matches.sort_by(|a, b| a.relative.cmp(&b.relative).then(a.line.cmp(&b.line)));
    let truncated = full.load(Ordering::Relaxed) || matches.len() > MAX_MATCHES;
    matches.truncate(MAX_MATCHES);
    Ok(SearchResult { matches, truncated })
}

/// Searches a single file on disk using the same matcher, binary check and
/// preview clipping as [`search_project`], without walking the project.
pub fn search_file(
    root: &Path,
    path: &Path,
    options: &SearchOptions,
    cancel: &AtomicBool,
) -> Result<SearchResult, String> {
    let query = options.query.trim();
    if query.is_empty() || cancel.load(Ordering::Acquire) {
        return Ok(SearchResult {
            matches: Vec::new(),
            truncated: false,
        });
    }
    let matcher = build_matcher(options, query)?;
    let Ok(metadata) = std::fs::metadata(path) else {
        return Ok(SearchResult {
            matches: Vec::new(),
            truncated: false,
        });
    };
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
        return Ok(SearchResult {
            matches: Vec::new(),
            truncated: false,
        });
    }
    let Some(file_cache::Contents::Text(text)) = file_cache::read(path, &metadata) else {
        return Ok(SearchResult {
            matches: Vec::new(),
            truncated: false,
        });
    };
    let expanded = crate::scm::expand_home(root);
    let relative = path
        .strip_prefix(&expanded)
        .or_else(|_| path.strip_prefix(root))
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| crate::scm::path_to_js(path))
        });
    let mut searcher = SearcherBuilder::new()
        .binary_detection(BinaryDetection::none())
        .line_number(true)
        .build();
    let mut lines: Vec<(u32, u32, String)> = Vec::new();
    let mut truncated = false;
    let sink = Lossy(|number, line: &str| {
        if lines.len() >= MAX_MATCHES {
            truncated = true;
            return Ok(false);
        }
        let line = line.trim_end_matches(['\n', '\r']);
        let column = matcher
            .find(line.as_bytes())
            .ok()
            .flatten()
            .and_then(|found| line.get(..found.start()))
            .map_or(1, |before| before.chars().count() as u32 + 1);
        lines.push((number as u32, column, clip_preview(line, column)));
        Ok(!cancel.load(Ordering::Relaxed))
    });
    if searcher.search_slice(&matcher, &text, sink).is_err() || cancel.load(Ordering::Acquire) {
        return Ok(SearchResult {
            matches: Vec::new(),
            truncated: false,
        });
    }
    let shown = crate::scm::path_to_js(path);
    let matches = lines
        .into_iter()
        .map(|(line, column, preview)| SearchMatch {
            path: shown.clone(),
            relative: relative.clone(),
            line,
            column,
            preview,
        })
        .collect();
    Ok(SearchResult { matches, truncated })
}

/// Counts every replacement that [`replace_in_projects`] would perform,
/// without writing any file.
pub fn count_replacements(
    searches: &[SearchOptions],
    replacement: &str,
    target: &ReplaceTarget,
    skip: &HashSet<String>,
    cancel: &AtomicBool,
) -> Result<ReplaceReport, String> {
    run_replace(searches, replacement, target, skip, cancel, true)
}

/// Replaces matches across the given projects according to `target`, leaving
/// paths in `skip`, non-UTF-8 files, binary files and oversized files intact.
pub fn replace_in_projects(
    searches: &[SearchOptions],
    replacement: &str,
    target: &ReplaceTarget,
    skip: &HashSet<String>,
    cancel: &AtomicBool,
) -> Result<ReplaceReport, String> {
    run_replace(searches, replacement, target, skip, cancel, false)
}

fn is_skipped(
    path: &Path,
    shown: &str,
    skip: &HashSet<String>,
    skip_canonical: &HashSet<PathBuf>,
) -> bool {
    if skip.is_empty() {
        return false;
    }
    if skip.contains(shown) {
        return true;
    }
    !skip_canonical.is_empty()
        && path
            .canonicalize()
            .is_ok_and(|canonical| skip_canonical.contains(&canonical))
}

fn replace_lines(
    text: &str,
    matcher: &RegexMatcher,
    replacement: &str,
    regex: bool,
    only_line: Option<u32>,
) -> Result<(Vec<u8>, usize), String> {
    let (bom, body) = match text.strip_prefix('\u{feff}') {
        Some(rest) => ("\u{feff}", rest),
        None => ("", text),
    };
    let mut out = Vec::with_capacity(text.len());
    out.extend_from_slice(bom.as_bytes());
    let mut total_matches = 0usize;
    let mut caps = matcher.new_captures().map_err(|error| error.to_string())?;
    for (index, chunk) in body.split_inclusive('\n').enumerate() {
        let line_num = (index + 1) as u32;
        let (line, ending) = if let Some(stripped) = chunk.strip_suffix("\r\n") {
            (stripped, "\r\n")
        } else if let Some(stripped) = chunk.strip_suffix('\n') {
            (stripped, "\n")
        } else {
            (chunk, "")
        };
        if only_line.is_some_and(|target| target != line_num) {
            out.extend_from_slice(chunk.as_bytes());
            continue;
        }
        let mut line_matches = 0usize;
        matcher
            .replace_with_captures(line.as_bytes(), &mut caps, &mut out, |caps, dst| {
                line_matches += 1;
                if regex {
                    caps.interpolate(
                        |name| matcher.capture_index(name),
                        line.as_bytes(),
                        replacement.as_bytes(),
                        dst,
                    );
                } else {
                    dst.extend_from_slice(replacement.as_bytes());
                }
                true
            })
            .map_err(|error| error.to_string())?;
        total_matches += line_matches;
        out.extend_from_slice(ending.as_bytes());
    }
    Ok((out, total_matches))
}

struct ReplaceContext<'a> {
    matcher: &'a RegexMatcher,
    replacement: &'a str,
    regex: bool,
    skip: &'a HashSet<String>,
    skip_canonical: &'a HashSet<PathBuf>,
    dry_run: bool,
    report: &'a Mutex<ReplaceReport>,
}

/// Checks whether an oversized file contains at least one match without
/// loading the entire file into memory.
fn oversized_file_matches(
    path: &Path,
    matcher: &RegexMatcher,
    only_line: Option<u32>,
) -> std::io::Result<bool> {
    let file = std::fs::File::open(path)?;
    let mut matched = false;
    let mut searcher = SearcherBuilder::new()
        .binary_detection(BinaryDetection::none())
        .line_number(true)
        .build();
    let sink = Bytes(|line_num, _| {
        if let Some(target) = only_line {
            if line_num == target as u64 {
                matched = true;
                return Ok(false);
            }
            return Ok(line_num < target as u64);
        }
        matched = true;
        Ok(false)
    });
    searcher.search_file(matcher, &file, sink)?;
    Ok(matched)
}

impl ReplaceContext<'_> {
    fn replace_file(
        &self,
        path: &Path,
        relative: String,
        only_line: Option<u32>,
    ) -> Result<(), String> {
        let shown = crate::scm::path_to_js(path);
        let record_skip = |reason: SkipReason| {
            let mut guard = self.report.lock().unwrap_or_else(|p| p.into_inner());
            guard.skipped.push(SkippedFile {
                path: shown.clone(),
                relative: relative.clone(),
                reason,
            });
        };
        let metadata = match std::fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) => {
                record_skip(SkipReason::Io(error.to_string()));
                return Ok(());
            }
        };
        if metadata.len() > MAX_FILE_BYTES {
            match oversized_file_matches(path, self.matcher, only_line) {
                Ok(true) => record_skip(SkipReason::TooLarge),
                Ok(false) => {}
                Err(error) => record_skip(SkipReason::Io(error.to_string())),
            }
            return Ok(());
        }
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                record_skip(SkipReason::Io(error.to_string()));
                return Ok(());
            }
        };
        if bytes.len() as u64 > MAX_FILE_BYTES {
            if self.matcher.is_match(&bytes).unwrap_or(false) {
                record_skip(SkipReason::TooLarge);
            }
            return Ok(());
        }
        if bytes.contains(&0) {
            if self.matcher.is_match(&bytes).unwrap_or(false) {
                record_skip(SkipReason::Binary);
            }
            return Ok(());
        }
        let text = match std::str::from_utf8(&bytes) {
            Ok(text) => text,
            Err(_) => {
                if self.matcher.is_match(&bytes).unwrap_or(false) {
                    record_skip(SkipReason::NotUtf8);
                }
                return Ok(());
            }
        };
        let (replaced, matches) =
            replace_lines(text, self.matcher, self.replacement, self.regex, only_line)?;
        if matches == 0 || replaced == bytes {
            return Ok(());
        }
        if is_skipped(path, &shown, self.skip, self.skip_canonical) {
            record_skip(SkipReason::UnsavedEdits);
            return Ok(());
        }
        if !self.dry_run {
            if let Err(error) = std::fs::write(path, &replaced) {
                record_skip(SkipReason::Io(error.to_string()));
                return Ok(());
            }
            file_cache::invalidate(path);
        }
        let mut guard = self.report.lock().unwrap_or_else(|p| p.into_inner());
        guard.matches += matches;
        guard.files += 1;
        Ok(())
    }
}

fn relative_to_any(path: &Path, searches: &[SearchOptions]) -> String {
    for options in searches {
        let root = crate::scm::expand_home(Path::new(&options.cwd));
        if let Ok(relative) = path.strip_prefix(&root) {
            return relative.to_string_lossy().replace('\\', "/");
        }
    }
    crate::scm::path_to_js(path)
}

fn run_replace(
    searches: &[SearchOptions],
    replacement: &str,
    target: &ReplaceTarget,
    skip: &HashSet<String>,
    cancel: &AtomicBool,
    dry_run: bool,
) -> Result<ReplaceReport, String> {
    let Some(first) = searches.first() else {
        return Ok(ReplaceReport::default());
    };
    let query = first.query.trim();
    if query.is_empty() || cancel.load(Ordering::Acquire) {
        return Ok(ReplaceReport::default());
    }
    let matcher = build_matcher(first, query)?;
    let skip_canonical: HashSet<PathBuf> = skip
        .iter()
        .filter_map(|path| Path::new(path).canonicalize().ok())
        .collect();
    let report = Mutex::new(ReplaceReport::default());
    let ctx = ReplaceContext {
        matcher: &matcher,
        replacement,
        regex: first.regex,
        skip,
        skip_canonical: &skip_canonical,
        dry_run,
        report: &report,
    };

    match target {
        ReplaceTarget::File(target_path) => {
            let path = Path::new(target_path);
            let relative = relative_to_any(path, searches);
            ctx.replace_file(path, relative, None)?;
        }
        ReplaceTarget::Line {
            path: target_path,
            line,
        } => {
            let path = Path::new(target_path);
            let relative = relative_to_any(path, searches);
            ctx.replace_file(path, relative, Some(*line))?;
        }
        ReplaceTarget::All => {
            let seen = Mutex::new(HashSet::<String>::new());
            let first_error = Mutex::new(None::<String>);
            for options in searches {
                if cancel.load(Ordering::Acquire) {
                    break;
                }
                let expanded = crate::scm::expand_home(Path::new(&options.cwd));
                let root = expanded.as_path();
                if !crate::files::is_indexable_root(root) {
                    continue;
                }
                let filters = PathFilters::new(&options.include, &options.exclude)?;
                let (ctx, filters, seen, first_error) = (&ctx, &filters, &seen, &first_error);
                walker_with_limit(root, options.include_ignored, filters.exclude.clone(), None)
                    .threads(search_threads())
                    .build_parallel()
                    .run(|| {
                        Box::new(move |entry| {
                            if cancel.load(Ordering::Relaxed) {
                                return WalkState::Quit;
                            }
                            let Ok(entry) = entry else {
                                return WalkState::Continue;
                            };
                            if searched_file(&entry).is_none() {
                                return WalkState::Continue;
                            }
                            let path = entry.path();
                            let Ok(relative) = path.strip_prefix(root) else {
                                return WalkState::Continue;
                            };
                            if !filters.allow(relative) {
                                return WalkState::Continue;
                            }
                            let shown = crate::scm::path_to_js(path);
                            {
                                let mut seen = seen.lock().unwrap_or_else(|p| p.into_inner());
                                if !seen.insert(shown.clone()) {
                                    return WalkState::Continue;
                                }
                            }
                            let relative = relative.to_string_lossy().replace('\\', "/");
                            if let Err(error) = ctx.replace_file(path, relative, None) {
                                let mut slot =
                                    first_error.lock().unwrap_or_else(|p| p.into_inner());
                                if slot.is_none() {
                                    *slot = Some(error);
                                }
                                return WalkState::Quit;
                            }
                            WalkState::Continue
                        })
                    });
                if let Some(error) = first_error.lock().unwrap_or_else(|p| p.into_inner()).take() {
                    return Err(error);
                }
            }
        }
    }

    let mut result = report.into_inner().unwrap_or_else(|p| p.into_inner());
    result
        .skipped
        .sort_by(|a, b| a.relative.cmp(&b.relative).then(a.path.cmp(&b.path)));
    Ok(result)
}

#[cfg(test)]
fn find_on_line(line: &str, needle: &str, options: &SearchOptions) -> Option<u32> {
    let matcher = regex::RegexBuilder::new(&regex::escape(needle))
        .case_insensitive(!options.case_sensitive)
        .build()
        .ok()?;
    find_with_matcher(line, &matcher, options.whole_word)
}

#[cfg(test)]
fn find_with_matcher(line: &str, matcher: &regex::Regex, whole_word: bool) -> Option<u32> {
    let result = matcher
        .find_iter(line)
        .find(|m| !whole_word || is_word_boundary(line, m.start(), m.len()))
        .map(|m| (line[..m.start()].chars().count() + 1) as u32);
    result
}

#[cfg(test)]
fn is_word_boundary(line: &str, start: usize, len: usize) -> bool {
    let word = |ch: char| ch.is_alphanumeric() || ch == '_';
    !line[..start].chars().next_back().is_some_and(word)
        && !line[start + len..].chars().next().is_some_and(word)
}

fn glob_tokens(value: &Option<String>) -> Vec<String> {
    value
        .as_deref()
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(ToString::to_string)
        .collect()
}

/// The "files to include" and "files to exclude" filters of a search. Each
/// is a comma-separated list of globs read the way a `.gitignore` line (and
/// ripgrep's `--glob`) is: `*.rs` is any Rust file, `src` everything in a
/// folder or file of that name, `src/*.rs` only the files right in `src`,
/// `src/**/*.rs` those at any depth below it. They narrow what the walk
/// finds and never bring back a file that is ignored.
struct PathFilters {
    include: Option<Gitignore>,
    exclude: Option<Gitignore>,
}

impl PathFilters {
    fn new(include: &Option<String>, exclude: &Option<String>) -> Result<Self, String> {
        Ok(Self {
            include: glob_set(include)?,
            exclude: glob_set(exclude)?,
        })
    }

    /// Whether the file at `relative` (to the search's root) is searched.
    fn allow(&self, relative: &Path) -> bool {
        let matches = |globs: &Gitignore| {
            globs
                .matched_path_or_any_parents(relative, false)
                .is_ignore()
        };
        self.include.as_ref().is_none_or(matches) && !self.exclude.as_ref().is_some_and(matches)
    }
}

/// The globs of one filter, or None when it names none.
fn glob_set(value: &Option<String>) -> Result<Option<Gitignore>, String> {
    let globs = glob_tokens(value);
    if globs.is_empty() {
        return Ok(None);
    }
    // The paths matched are relative, so the set needs no root of its own.
    let mut builder = GitignoreBuilder::new("");
    for glob in &globs {
        // `./src` is `src` from the root; a leading `!` or `#` is part of a
        // name here, not a negation or a comment.
        let glob = glob.trim_start_matches("./");
        let line = match glob.chars().next() {
            Some('!' | '#') => format!("\\{glob}"),
            _ => glob.to_owned(),
        };
        builder
            .add_line(None, &line)
            .map_err(|error| error.to_string())?;
    }
    builder.build().map(Some).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn options(query: &str) -> SearchOptions {
        SearchOptions {
            cwd: String::new(),
            query: query.into(),
            case_sensitive: false,
            whole_word: false,
            regex: false,
            include: None,
            exclude: None,
            search_id: String::new(),
            include_ignored: false,
        }
    }
    fn git(root: &Path, args: &[&str]) {
        assert!(std::process::Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap()
            .status
            .success());
    }
    #[test]
    fn git_search_reaches_ignored_files_only_on_request() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-q"]);
        let write = |relative: &str, text: &str| {
            let path = root.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(".gitignore", ".env\nnode_modules/\nenv/\nlogs/\n");
        write("src/a.rs", "let key = \"zzneedle\";\n");
        write(".env", "KEY=zzneedle\n");
        write("node_modules/pkg/index.js", "zzneedle\n");
        // A Python environment under a name the skip list does not know.
        write("env/pyvenv.cfg", "home = /usr/bin\n");
        write("env/lib/site.py", "zzneedle\n");
        // An ignored folder that is not an environment is still searched.
        write("logs/app.log", "zzneedle\n");
        git(root, &["add", ".gitignore", "src/a.rs"]);
        let found = |include: bool| {
            let mut found: Vec<String> = search_project(
                root,
                &SearchOptions {
                    include_ignored: include,
                    ..options("zzneedle")
                },
                &AtomicBool::new(false),
            )
            .unwrap()
            .matches
            .into_iter()
            .map(|m| m.relative)
            .collect();
            found.sort();
            found
        };
        assert_eq!(found(false), ["src/a.rs"]);
        assert_eq!(
            found(true),
            [".env", "logs/app.log", "src/a.rs"],
            "node_modules and the Python environment stay out"
        );
    }

    #[test]
    fn fallback_finds_literal_content_and_unicode_columns_and_skips_binary() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.txt"), "first\né🙂 Needle.*\n").unwrap();
        std::fs::write(dir.path().join("binary"), b"\0Needle.*").unwrap();
        let result =
            search_project(dir.path(), &options("needle.*"), &AtomicBool::new(false)).unwrap();
        assert_eq!(result.matches.len(), 1);
        assert_eq!((result.matches[0].line, result.matches[0].column), (2, 4));
        assert!(!result.truncated);
        assert!(
            search_project(dir.path(), &options("absent"), &AtomicBool::new(false))
                .unwrap()
                .matches
                .is_empty()
        );
        assert!(
            search_project(dir.path(), &options("needle"), &AtomicBool::new(true))
                .unwrap()
                .matches
                .is_empty()
        );
    }
    #[test]
    fn search_honors_filters_and_stops_at_the_match_limit() {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "--quiet"]);
        std::fs::write(dir.path().join("many.txt"), "needle\n".repeat(2000)).unwrap();
        std::fs::write(dir.path().join("other.rs"), "needle\n").unwrap();
        git(dir.path(), &["add", "."]);
        let cancel = AtomicBool::new(false);
        let mut opts = options("needle");
        opts.include = Some("*.rs".into());
        let found = search_project(dir.path(), &opts, &cancel).unwrap();
        assert_eq!(found.matches.len(), 1);
        assert_eq!(found.matches[0].relative, "other.rs");
        let limited = search_project(dir.path(), &options("needle"), &cancel).unwrap();
        assert_eq!(limited.matches.len(), 500);
        assert!(limited.truncated);
        assert!(limited
            .matches
            .iter()
            .all(|m| m.preview == "needle" && m.line > 0 && m.column == 1));
        // Results read by path, then line.
        assert!(limited
            .matches
            .windows(2)
            .all(|pair| (&pair[0].relative, pair[0].line) < (&pair[1].relative, pair[1].line)));
        assert!(search_project(dir.path(), &options("nothing"), &cancel)
            .unwrap()
            .matches
            .is_empty());
    }
    #[test]
    fn include_and_exclude_filters_are_globs_like_gitignore_lines() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "--quiet"]);
        let write = |relative: &str| {
            let path = root.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "zzneedle\n").unwrap();
        };
        std::fs::write(root.join(".gitignore"), "ignored.rs\n").unwrap();
        for file in [
            "top.rs",
            "ignored.rs",
            "src/a.rs",
            "src/a.rs.bak",
            "src/deep/b.rs",
            "src/deep/notes.md",
            "docs/src/c.rs",
            "build/out.rs",
            "!odd.txt",
        ] {
            write(file);
        }
        let found = |include: Option<&str>, exclude: Option<&str>| {
            let mut found: Vec<String> = search_project(
                root,
                &SearchOptions {
                    include: include.map(str::to_owned),
                    exclude: exclude.map(str::to_owned),
                    ..options("zzneedle")
                },
                &AtomicBool::new(false),
            )
            .unwrap()
            .matches
            .into_iter()
            .map(|m| m.relative)
            .collect();
            found.sort();
            found
        };
        let rust = [
            "build/out.rs",
            "docs/src/c.rs",
            "src/a.rs",
            "src/deep/b.rs",
            "top.rs",
        ];
        // An extension at any depth, and only that extension.
        assert_eq!(found(Some("*.rs"), None), rust);
        assert_eq!(found(Some("**/*.rs"), None), rust);
        // A path with a slash starts at the root; `*` stays in one folder
        // and `**` crosses them.
        assert_eq!(found(Some("src/*.rs"), None), ["src/a.rs"]);
        assert_eq!(
            found(Some("src/**/*.rs"), None),
            ["src/a.rs", "src/deep/b.rs"]
        );
        assert_eq!(
            found(Some("./src/deep"), None),
            found(Some("src/deep/**"), None)
        );
        assert_eq!(
            found(Some("src/deep"), None),
            ["src/deep/b.rs", "src/deep/notes.md"]
        );
        // A bare name is a folder (or file) of that name anywhere.
        assert_eq!(
            found(Some("src"), None),
            [
                "docs/src/c.rs",
                "src/a.rs",
                "src/a.rs.bak",
                "src/deep/b.rs",
                "src/deep/notes.md"
            ]
        );
        // Several globs, with spaces around the commas.
        assert_eq!(
            found(Some("*.md , top.rs"), None),
            ["src/deep/notes.md", "top.rs"]
        );
        // Excludes take files and whole folders out, also from an include.
        assert_eq!(
            found(Some("*.rs"), Some("build/, src/deep")),
            ["docs/src/c.rs", "src/a.rs", "top.rs"]
        );
        assert_eq!(found(None, Some("*.rs, *.bak, *.md")), ["!odd.txt"]);
        // A leading `!` is part of the name, not a negation.
        assert_eq!(found(Some("!odd.txt"), None), ["!odd.txt"]);
        // An include never brings back a file that is ignored.
        assert!(found(Some("ignored.rs"), None).is_empty());
    }

    #[test]
    fn several_projects_share_the_threads_of_one_search() {
        // A few projects split the threads; none is left without one.
        assert_eq!(share_threads(1, 10), (1, 10));
        assert_eq!(share_threads(2, 10), (2, 5));
        assert_eq!(share_threads(3, 10), (3, 3));
        assert_eq!(share_threads(10, 10), (10, 1));
        // More projects than threads take turns, one thread each.
        assert_eq!(share_threads(40, 10), (10, 1));
        assert_eq!(share_threads(5, 1), (1, 1));
        assert_eq!(share_threads(0, 10), (1, 10));
        assert_eq!(share_threads(3, 0), (1, 1));
        for projects in 1..=64 {
            for threads in 1..=12 {
                let (at_once, each) = share_threads(projects, threads);
                assert!(each >= 1 && at_once * each <= threads);
            }
        }

        // More projects than any machine has threads for: each one's result
        // comes back, in the order asked.
        let dir = tempfile::tempdir().unwrap();
        let searches: Vec<SearchOptions> = (0..30)
            .map(|project| {
                let root = dir.path().join(format!("project-{project}"));
                std::fs::create_dir_all(&root).unwrap();
                for file in 0..=project % 3 {
                    std::fs::write(root.join(format!("{file}.txt")), "zzneedle\n").unwrap();
                }
                SearchOptions {
                    cwd: root.to_string_lossy().into_owned(),
                    ..options("zzneedle")
                }
            })
            .collect();
        let found = search_projects(&searches, &AtomicBool::new(false));
        assert_eq!(found.len(), 30);
        for (project, (result, options)) in found.iter().zip(&searches).enumerate() {
            let matches = &result.as_ref().unwrap().matches;
            assert_eq!(matches.len(), project % 3 + 1, "project {project}");
            assert!(matches.iter().all(|m| m.path.starts_with(&options.cwd)));
        }
        // One project's mistake is its own result; a missing folder is empty.
        let mut broken = searches[0].clone();
        broken.cwd = dir.path().join("gone").to_string_lossy().into_owned();
        let found = search_projects(&[broken, searches[1].clone()], &AtomicBool::new(false));
        assert!(found[0].as_ref().unwrap().matches.is_empty());
        assert_eq!(found[1].as_ref().unwrap().matches.len(), 2);
        assert!(search_projects(&[], &AtomicBool::new(false)).is_empty());
    }

    #[test]
    fn a_huge_line_is_previewed_as_a_short_window_around_the_match() {
        assert_eq!(clip_preview("short line", 3), "short line");
        let line = format!("{}needle{}", "é".repeat(5000), "ü".repeat(5000));
        let preview = clip_preview(&line, 5001);
        assert!(
            preview.chars().count() <= PREVIEW_CHARS + 2,
            "{}",
            preview.chars().count()
        );
        assert!(preview.contains("needle"), "the match stays in view");
        assert!(preview.starts_with('…') && preview.ends_with('…'));
        // A match near the start keeps the start.
        let head = format!("needle{}", "x".repeat(10_000));
        let preview = clip_preview(&head, 1);
        assert!(
            preview.starts_with("needle") && preview.ends_with('…') && !preview.starts_with('…')
        );
        // A column past the end (regex searches report 1) never panics.
        assert!(clip_preview(&"y".repeat(1000), 99_999).is_empty());
        // Searching a repository gives the same short windows.
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "--quiet"]);
        std::fs::write(
            dir.path().join("bundle.min.js"),
            format!("{}needle{}\n", "a".repeat(400_000), "b".repeat(400_000)),
        )
        .unwrap();
        git(dir.path(), &["add", "."]);
        let found =
            search_project(dir.path(), &options("needle"), &AtomicBool::new(false)).unwrap();
        assert_eq!(found.matches.len(), 1);
        let m = &found.matches[0];
        assert!(
            m.preview.chars().count() <= PREVIEW_CHARS + 2,
            "{}",
            m.preview.len()
        );
        assert!(m.preview.contains("needle"));
        assert_eq!(
            m.column, 400_001,
            "opening the file still lands on the match"
        );
    }

    #[test]
    fn matches_arrive_per_file_and_a_second_search_reads_from_memory() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("a.txt"), "needle one\nneedle two\n").unwrap();
        std::fs::write(root.join("b.txt"), "a needle\n").unwrap();
        std::fs::write(root.join("c.txt"), "nothing here\n").unwrap();
        let streamed = Mutex::new(Vec::new());
        let found = search_project_streaming(
            &root,
            &options("needle"),
            &AtomicBool::new(false),
            &|file: &[SearchMatch]| {
                let mut streamed = streamed.lock().unwrap();
                streamed.push((file[0].relative.clone(), file.len()));
            },
        )
        .unwrap();
        let mut streamed = streamed.into_inner().unwrap();
        streamed.sort();
        assert_eq!(streamed, [("a.txt".to_owned(), 2), ("b.txt".to_owned(), 1)]);
        assert_eq!(found.matches.len(), 3);
        // Every file read is kept, even one without a match.
        assert!(file_cache::kept(&root.join("c.txt")));

        // An edited file is read again; the others come from memory.
        std::fs::write(root.join("b.txt"), "no match any more, a longer line\n").unwrap();
        let found = search_project(&root, &options("needle"), &AtomicBool::new(false)).unwrap();
        let files: Vec<_> = found.matches.iter().map(|m| m.relative.as_str()).collect();
        assert_eq!(files, ["a.txt", "a.txt"]);

        // Warming reads a project without searching it.
        std::fs::write(root.join("d.txt"), "warm\n").unwrap();
        warm_project(&root, false, &AtomicBool::new(false));
        assert!(file_cache::kept(&root.join("d.txt")));
    }

    #[test]
    fn regular_expressions_find_their_column_and_a_broken_one_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.py"), "x = 1\nlet value_42 = f()\n").unwrap();
        let mut opts = options(r"value_\d+");
        opts.regex = true;
        let found = search_project(dir.path(), &opts, &AtomicBool::new(false)).unwrap();
        assert_eq!(found.matches.len(), 1);
        assert_eq!((found.matches[0].line, found.matches[0].column), (2, 5));
        opts.query = "(".into();
        assert!(search_project(dir.path(), &opts, &AtomicBool::new(false)).is_err());
    }

    #[test]
    fn whole_word_unicode_does_not_slice_inside_utf8() {
        let mut opts = options("é");
        opts.whole_word = true;
        assert_eq!(find_on_line("café é!", "é", &opts), Some(6));
    }

    fn root_options(root: &Path, query: &str) -> SearchOptions {
        SearchOptions {
            cwd: root.to_string_lossy().into_owned(),
            ..options(query)
        }
    }

    #[test]
    fn replace_literal_honors_include_exclude_and_keeps_dollar_literal() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("application/api")).unwrap();
        std::fs::create_dir_all(root.join("ignored_dir")).unwrap();
        std::fs::write(
            root.join("application/api/users.py"),
            "call(\"company_identity_management/create_user\")\n",
        )
        .unwrap();
        std::fs::write(
            root.join("config.json"),
            "{\"a\": \"company_identity_management/create_user\", \"b\": \"company_identity_management/create_user\"}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("ignored_dir/other.json"),
            "\"company_identity_management/create_user\"\n",
        )
        .unwrap();
        std::fs::write(
            root.join("notes.txt"),
            "company_identity_management/create_user\n",
        )
        .unwrap();

        let mut opts = root_options(root, "company_identity_management/create_user");
        opts.include = Some("application/api, *.json".into());
        opts.exclude = Some("ignored_dir".into());
        let cancel = AtomicBool::new(false);
        let skip = HashSet::new();

        let counted = count_replacements(
            std::slice::from_ref(&opts),
            "company_identity_management/add_user$1",
            &ReplaceTarget::All,
            &skip,
            &cancel,
        )
        .unwrap();
        assert_eq!((counted.matches, counted.files), (3, 2));
        assert!(counted.skipped.is_empty());

        let report = replace_in_projects(
            std::slice::from_ref(&opts),
            "company_identity_management/add_user$1",
            &ReplaceTarget::All,
            &skip,
            &cancel,
        )
        .unwrap();
        assert_eq!(report, counted);

        assert_eq!(
            std::fs::read_to_string(root.join("application/api/users.py")).unwrap(),
            "call(\"company_identity_management/add_user$1\")\n"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("config.json")).unwrap(),
            "{\"a\": \"company_identity_management/add_user$1\", \"b\": \"company_identity_management/add_user$1\"}\n"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("ignored_dir/other.json")).unwrap(),
            "\"company_identity_management/create_user\"\n",
            "excluded folder stays untouched"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("notes.txt")).unwrap(),
            "company_identity_management/create_user\n",
            "file outside include filter stays untouched"
        );
        // Empty replacement deletes matches.
        let mut del_opts = root_options(root, "add_user$1");
        del_opts.include = Some("application/api".into());
        let deleted =
            replace_in_projects(&[del_opts], "", &ReplaceTarget::All, &skip, &cancel).unwrap();
        assert_eq!((deleted.matches, deleted.files), (1, 1));
        assert_eq!(
            std::fs::read_to_string(root.join("application/api/users.py")).unwrap(),
            "call(\"company_identity_management/\")\n"
        );
    }

    #[test]
    fn replace_case_insensitive_and_whole_word_match_search() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let file = root.join("words.txt");
        std::fs::write(&file, "Foo bar_foo (FOO) foo. foobar\n").unwrap();

        let mut opts = root_options(root, "foo");
        opts.case_sensitive = false;
        opts.whole_word = true;
        let cancel = AtomicBool::new(false);

        let found = search_project(root, &opts, &cancel).unwrap();
        assert_eq!(found.matches.len(), 1);

        let report = replace_in_projects(
            std::slice::from_ref(&opts),
            "baz",
            &ReplaceTarget::All,
            &HashSet::new(),
            &cancel,
        )
        .unwrap();
        assert_eq!((report.matches, report.files), (3, 1));
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "baz bar_foo (baz) baz. foobar\n"
        );

        // Same-length rewrite invalidates file_cache so search sees disk immediately.
        let after = search_project(root, &opts, &cancel).unwrap();
        assert!(after.matches.is_empty());
    }

    #[test]
    fn replace_regex_expands_numbered_named_and_whole_captures() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let file = root.join("routes.rs");
        std::fs::write(
            &file,
            "route(\"v1\", \"users\")\nroute(\"v2\", \"items\")\n",
        )
        .unwrap();

        let mut opts = root_options(root, r#"route\("(?P<ver>v\d+)", "(\w+)"\)"#);
        opts.regex = true;
        let report = replace_in_projects(
            &[opts],
            "api_${ver}_$2 /* $0 */",
            &ReplaceTarget::All,
            &HashSet::new(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!((report.matches, report.files), (2, 1));
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "api_v1_users /* route(\"v1\", \"users\") */\napi_v2_items /* route(\"v2\", \"items\") */\n"
        );
    }

    #[test]
    fn replace_all_goes_past_the_search_match_limit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("big.txt"), "needle\n".repeat(650)).unwrap();
        let opts = root_options(root, "needle");
        let cancel = AtomicBool::new(false);

        let search = search_project(root, &opts, &cancel).unwrap();
        assert_eq!(search.matches.len(), MAX_MATCHES);
        assert!(search.truncated);

        let counted = count_replacements(
            std::slice::from_ref(&opts),
            "fixed",
            &ReplaceTarget::All,
            &HashSet::new(),
            &cancel,
        )
        .unwrap();
        assert_eq!((counted.matches, counted.files), (650, 1));

        let report = replace_in_projects(
            std::slice::from_ref(&opts),
            "fixed",
            &ReplaceTarget::All,
            &HashSet::new(),
            &cancel,
        )
        .unwrap();
        assert_eq!(report, counted);
        assert_eq!(
            std::fs::read_to_string(root.join("big.txt")).unwrap(),
            "fixed\n".repeat(650)
        );
    }

    #[test]
    fn replace_preserves_crlf_bom_missing_final_newline_and_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let file = root.join("script.sh");
        let initial = "\u{feff}old line 1\r\nkeep line 2\r\nold line 3";
        std::fs::write(&file, initial.as_bytes()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        let mut opts = root_options(root, r"old.*");
        opts.regex = true;
        let report = replace_in_projects(
            &[opts],
            "new",
            &ReplaceTarget::All,
            &HashSet::new(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!((report.matches, report.files), (2, 1));
        assert_eq!(
            std::fs::read(&file).unwrap(),
            "\u{feff}new\r\nkeep line 2\r\nnew".as_bytes()
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o755);
        }
    }

    #[test]
    fn replace_skips_and_reports_non_utf8_binary_and_unsaved_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ok = root.join("ok.txt");
        let non_utf8 = root.join("bad_utf8.txt");
        let binary = root.join("bin.dat");
        let unrelated_binary = root.join("image.png");
        let dirty = root.join("dirty.txt");
        let huge_no_match = root.join("huge_no_match.txt");
        let huge_match = root.join("huge_match.txt");

        std::fs::write(&ok, "needle\n").unwrap();
        std::fs::write(&non_utf8, b"\xff\xfeneedle\n").unwrap();
        std::fs::write(&binary, b"\0needle\n").unwrap();
        std::fs::write(&unrelated_binary, b"\x89PNG\0\0\0").unwrap();
        std::fs::write(&dirty, "needle\n").unwrap();
        // Oversized file without the query must not be reported as skipped.
        std::fs::File::create(&huge_no_match)
            .unwrap()
            .set_len(MAX_FILE_BYTES + 1)
            .unwrap();
        // Oversized file containing the query is reported as TooLarge and left untouched.
        {
            use std::io::{Seek, SeekFrom, Write};
            let mut file = std::fs::File::create(&huge_match).unwrap();
            file.seek(SeekFrom::Start(MAX_FILE_BYTES)).unwrap();
            file.write_all(b"needle\n").unwrap();
        }
        let huge_match_len = std::fs::metadata(&huge_match).unwrap().len();
        assert!(huge_match_len > MAX_FILE_BYTES);

        let mut skip = HashSet::new();
        skip.insert(crate::scm::path_to_js(&dirty));

        let opts = root_options(root, "needle");
        let cancel = AtomicBool::new(false);
        let counted = count_replacements(
            std::slice::from_ref(&opts),
            "done",
            &ReplaceTarget::All,
            &skip,
            &cancel,
        )
        .unwrap();
        let report = replace_in_projects(
            std::slice::from_ref(&opts),
            "done",
            &ReplaceTarget::All,
            &skip,
            &cancel,
        )
        .unwrap();
        assert_eq!(report, counted);
        assert_eq!((report.matches, report.files), (1, 1));
        assert_eq!(std::fs::read_to_string(&ok).unwrap(), "done\n");
        assert_eq!(std::fs::read(&non_utf8).unwrap(), b"\xff\xfeneedle\n");
        assert_eq!(std::fs::read(&binary).unwrap(), b"\0needle\n");
        assert_eq!(std::fs::read_to_string(&dirty).unwrap(), "needle\n");
        assert_eq!(
            std::fs::metadata(&huge_no_match).unwrap().len(),
            MAX_FILE_BYTES + 1
        );
        assert_eq!(
            std::fs::metadata(&huge_match).unwrap().len(),
            huge_match_len
        );
        {
            use std::io::{Read, Seek, SeekFrom};
            let mut file = std::fs::File::open(&huge_match).unwrap();
            file.seek(SeekFrom::Start(MAX_FILE_BYTES)).unwrap();
            let mut tail = Vec::new();
            file.read_to_end(&mut tail).unwrap();
            assert_eq!(tail, b"needle\n", "oversized matching file stays untouched");
        }

        let reasons: Vec<(&str, &SkipReason)> = report
            .skipped
            .iter()
            .map(|s| (s.relative.as_str(), &s.reason))
            .collect();
        assert_eq!(
            reasons,
            vec![
                ("bad_utf8.txt", &SkipReason::NotUtf8),
                ("bin.dat", &SkipReason::Binary),
                ("dirty.txt", &SkipReason::UnsavedEdits),
                ("huge_match.txt", &SkipReason::TooLarge),
            ]
        );
    }

    #[test]
    fn replace_one_file_and_one_line_touch_nothing_else_and_skip_stale_lines() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let first = root.join("first.txt");
        let second = root.join("second.txt");
        std::fs::write(&first, "needle one\nneedle two needle\nneedle three\n").unwrap();
        std::fs::write(&second, "needle other\n").unwrap();

        let opts = root_options(root, "needle");
        let cancel = AtomicBool::new(false);
        let skip = HashSet::new();

        // One-line target changes only that line (both matches on line 2).
        let line_report = replace_in_projects(
            std::slice::from_ref(&opts),
            "hit",
            &ReplaceTarget::Line {
                path: crate::scm::path_to_js(&first),
                line: 2,
            },
            &skip,
            &cancel,
        )
        .unwrap();
        assert_eq!((line_report.matches, line_report.files), (2, 1));
        assert_eq!(
            std::fs::read_to_string(&first).unwrap(),
            "needle one\nhit two hit\nneedle three\n"
        );
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "needle other\n");

        // Running the same one-line target again when it no longer matches writes nothing.
        let stale_report = replace_in_projects(
            std::slice::from_ref(&opts),
            "hit",
            &ReplaceTarget::Line {
                path: crate::scm::path_to_js(&first),
                line: 2,
            },
            &skip,
            &cancel,
        )
        .unwrap();
        assert_eq!((stale_report.matches, stale_report.files), (0, 0));

        // One-file target changes all remaining matches in first.txt, leaving second.txt alone.
        let file_report = replace_in_projects(
            std::slice::from_ref(&opts),
            "hit",
            &ReplaceTarget::File(crate::scm::path_to_js(&first)),
            &skip,
            &cancel,
        )
        .unwrap();
        assert_eq!((file_report.matches, file_report.files), (2, 1));
        assert_eq!(
            std::fs::read_to_string(&first).unwrap(),
            "hit one\nhit two hit\nhit three\n"
        );
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "needle other\n");
    }

    #[test]
    fn search_file_searches_only_the_given_path_with_shared_matcher() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let target = root.join("src/target.rs");
        let sibling = root.join("src/other.rs");
        let binary = root.join("bin.dat");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(&target, "Foo bar_foo\n(FOO) line two\n").unwrap();
        std::fs::write(&sibling, "foo in another file\n").unwrap();
        std::fs::write(&binary, b"\0foo\n").unwrap();

        let mut opts = root_options(root, "foo");
        opts.whole_word = true;
        let cancel = AtomicBool::new(false);
        let found = search_file(root, &target, &opts, &cancel).unwrap();
        assert!(!found.truncated);
        assert_eq!(found.matches.len(), 2);
        assert_eq!(found.matches[0].relative, "src/target.rs");
        assert_eq!((found.matches[0].line, found.matches[0].column), (1, 1));
        assert_eq!((found.matches[1].line, found.matches[1].column), (2, 2));

        // Case-sensitive matches only exact case.
        opts.case_sensitive = true;
        let found = search_file(root, &target, &opts, &cancel).unwrap();
        assert!(found.matches.is_empty());

        // Binary file returns no matches.
        let found = search_file(root, &binary, &root_options(root, "foo"), &cancel).unwrap();
        assert!(found.matches.is_empty());

        // Stops at MAX_MATCHES with truncated set.
        let big = root.join("many.txt");
        std::fs::write(&big, "needle\n".repeat(600)).unwrap();
        let limited = search_file(root, &big, &root_options(root, "needle"), &cancel).unwrap();
        assert_eq!(limited.matches.len(), MAX_MATCHES);
        assert!(limited.truncated);
    }
}
