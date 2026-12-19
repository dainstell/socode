//! Native Inbox services. Provider adapters preserve the earlier desktop app's requests,
//! validation, response parsers and credential file formats.
mod avatar;
mod media;
pub use media::png as media_png;
pub mod azure_devops;
pub use avatar::png as avatar_png;
mod commits;
pub use commits::{pr_checkout, pr_merge_base, pr_merge_cleanup, PrCommit, PrMerge};
mod github;
pub mod gitlab;
pub mod jira;
pub mod linear;
pub mod monday;

use crate::{desktop_preferences::DesktopPreferences, session_groups::WorkItem, store::Store};
use chrono::{Datelike, Local, TimeZone};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    process::Command,
};

pub const PROVIDERS: [&str; 6] = [
    "github",
    "linear",
    "jira",
    "monday",
    "gitlab",
    "azuredevops",
];
pub fn provider_label(provider: &str) -> &'static str {
    match provider {
        "linear" => "Linear",
        "jira" => "Jira",
        "monday" => "monday.com",
        "gitlab" => "GitLab",
        "azuredevops" => "ADO",
        _ => "GitHub",
    }
}
pub fn is_tracker(provider: &str) -> bool {
    matches!(provider, "linear" | "jira" | "monday")
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Label {
    pub name: String,
    pub color: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Person {
    pub login: String,
    pub avatar_url: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Item {
    pub provider: String,
    pub kind: String,
    pub id: String,
    pub identifier: String,
    pub number: i64,
    pub title: String,
    pub url: String,
    pub state: String,
    pub state_type: String,
    pub state_reason: String,
    pub created_at: String,
    pub updated_at: String,
    pub labels: Vec<Label>,
    pub author: Person,
    pub assignees: Vec<Person>,
    pub draft: bool,
    pub repo: String,
    pub team_id: String,
    pub team_name: String,
    pub project_id: String,
    pub project_name: String,
    pub project_path: String,
    pub attention_reason: String,
}
impl Item {
    pub fn key(&self) -> String {
        let identity = if self.provider == "linear" {
            let id = if self.identifier.trim().is_empty() {
                self.id.trim()
            } else {
                self.identifier.trim()
            };
            if id.is_empty() {
                format!("linear:{}", self.number)
            } else {
                id.to_lowercase()
            }
        } else if self.provider == "jira" {
            let id = if self.id.trim().is_empty() {
                self.identifier.trim()
            } else {
                self.id.trim()
            };
            if id.is_empty() {
                format!("jira:{}", self.number)
            } else {
                id.to_lowercase()
            }
        } else if !self.repo.trim().is_empty() {
            format!(
                "{}:{}:{}",
                self.repo.trim().to_lowercase(),
                self.kind,
                self.number
            )
        } else if !self.url.trim().is_empty() {
            self.url.trim().to_lowercase()
        } else {
            format!("{}:{}", self.kind, self.number)
        };
        format!("{}:{identity}", self.provider)
    }
    pub fn reference(&self) -> String {
        if self.identifier.is_empty() {
            format!("#{}", self.number)
        } else {
            self.identifier.clone()
        }
    }
    pub fn updated_ms(&self) -> i64 {
        timestamp_ms(&self.updated_at)
    }
    pub fn status(&self) -> &'static str {
        if self.state.eq_ignore_ascii_case("merged") {
            "Merged"
        } else if matches!(
            self.state.to_lowercase().as_str(),
            "closed" | "done" | "resolved" | "removed" | "completed"
        ) || matches!(self.state_type.as_str(), "completed" | "canceled" | "done")
        {
            "Closed"
        } else if self.draft {
            "Draft"
        } else {
            "Open"
        }
    }
    pub fn work_item(&self) -> WorkItem {
        WorkItem {
            kind: self.kind.clone(),
            repo: self.repo.clone(),
            number: self.number.max(0) as u64,
            url: self.url.clone(),
        }
    }
    pub fn prompt(&self, body: &str, ask: bool) -> String {
        let mut prompt = self.base_prompt(body, ask);
        // A PR from a branch named for the item updates it (integrations::writeback).
        if self.provider == "monday" && !ask && self.number > 0 {
            let item = crate::integrations::WorkItem {
                provider: crate::integrations::Provider::Monday,
                id: self.number.to_string(),
                board_id: self.project_id.clone(),
                title: self.title.clone(),
                url: self.url.clone(),
                group: None,
                statuses: vec![],
                people: vec![],
                updated_at: None,
                cells: vec![],
            };
            prompt.push_str(&format!(
                "\n\nDo this work on a git branch named `{}`.",
                item.branch_name()
            ));
        }
        prompt
    }
    fn base_prompt(&self, body: &str, ask: bool) -> String {
        format!(
            "{}\n\n{} {}: {}\n{}\n\n{}",
            if ask {
                "Help me understand and discuss this work item."
            } else {
                "Work on this item. Read its description and discussion, inspect the project, and implement the required changes."
            },
            provider_label(&self.provider),
            self.reference(),
            self.title,
            self.url,
            body
        )
    }
}
pub fn timestamp_ms(value: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(value)
        .map(|at| at.timestamp_millis())
        .unwrap_or(0)
}
pub fn relative_time(value: &str) -> String {
    let at = timestamp_ms(value);
    if at == 0 {
        return String::new();
    }
    let seconds = ((crate::time::now_ms() as i64 - at).max(0)) / 1000;
    match seconds {
        0..60 => "now".into(),
        60..3600 => format!("{}m", seconds / 60),
        3600..86400 => format!("{}h", seconds / 3600),
        86400..604800 => format!("{}d", seconds / 86400),
        _ => chrono::DateTime::from_timestamp_millis(at)
            .map(|d| d.format("%b %-d").to_string())
            .unwrap_or_default(),
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Details {
    pub body: String,
    pub author: String,
    pub author_avatar_url: String,
    pub base_ref_name: String,
    pub head_ref_name: String,
    pub review_decision: String,
    /// GitHub pull requests: `MERGEABLE`, `CONFLICTING` or `UNKNOWN`.
    pub mergeable: String,
    pub merge_state_status: String,
}
impl Details {
    /// The pull request cannot be merged until its conflicts are resolved.
    pub fn conflicting(&self) -> bool {
        self.mergeable.eq_ignore_ascii_case("CONFLICTING")
    }
    /// GitHub has not worked out yet whether it can be merged.
    pub fn mergeable_unknown(&self) -> bool {
        self.mergeable.eq_ignore_ascii_case("UNKNOWN")
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Comment {
    pub id: String,
    pub kind: String,
    pub author: String,
    pub author_avatar_url: String,
    pub body: String,
    pub created_at: String,
    pub url: String,
    pub state: String,
    pub path: String,
    pub line: Option<i64>,
    pub resolved: bool,
    pub thread_id: String,
    pub replies: Vec<Comment>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Commit {
    pub oid: String,
    pub message_headline: String,
    pub author: String,
    pub committed_date: String,
    pub url: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Thread {
    pub comments: Vec<Comment>,
    pub commits: Vec<Commit>,
    pub truncated: bool,
    pub review_decision: String,
    pub base_ref_name: String,
    pub head_ref_name: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DiffFile {
    pub path: String,
    pub additions: i64,
    pub deletions: i64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Diff {
    pub additions: i64,
    pub deletions: i64,
    pub files: Vec<DiffFile>,
    pub patch: String,
    pub truncated: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Check {
    pub name: String,
    pub workflow: String,
    pub state: String,
    pub url: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Checks {
    pub head_oid: String,
    pub checks: Vec<Check>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Status {
    pub connected: bool,
    pub installed: bool,
    pub authenticated: bool,
    pub url: String,
    pub site: String,
    pub email: String,
    pub organization: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct OptionRow {
    pub id: String,
    pub name: String,
    pub key: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StatusFilter {
    pub open: bool,
    pub draft: bool,
    pub closed: bool,
    pub merged: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Filters {
    pub assigned_to_me: bool,
    pub hidden_projects: Vec<String>,
    pub hidden_linear_projects: Vec<String>,
    pub hidden_kinds: Vec<String>,
    /// Logins whose items are shown; empty shows every author.
    pub authors: Vec<String>,
    pub time: String,
    pub status: StatusFilter,
}
impl Default for Filters {
    fn default() -> Self {
        Self {
            assigned_to_me: false,
            hidden_projects: vec![],
            hidden_linear_projects: vec![],
            hidden_kinds: vec![],
            authors: vec![],
            time: "all".into(),
            status: StatusFilter::default(),
        }
    }
}
impl Filters {
    pub fn fetch_state(&self) -> &str {
        if self.status.closed || self.status.merged || !(self.status.open || self.status.draft) {
            "all"
        } else {
            "open"
        }
    }
    pub fn matches(&self, item: &Item, source: &str, search: &str) -> bool {
        if item.provider != source {
            return false;
        }
        let tracker = is_tracker(source);
        if !tracker
            && !((source == "gitlab" || source == "azuredevops") && self.assigned_to_me)
            && self.hidden_projects.contains(&item.project_path)
        {
            return false;
        }
        if !tracker && self.hidden_kinds.contains(&item.kind) {
            return false;
        }
        if !self.authors.is_empty() && !self.authors.contains(&item.author.login) {
            return false;
        }
        let linear_project = if item.project_id.is_empty() {
            "~none"
        } else {
            &item.project_id
        };
        if source == "linear"
            && self
                .hidden_linear_projects
                .iter()
                .any(|id| id == linear_project)
        {
            return false;
        }
        let s = &self.status;
        if (s.open || s.closed || (!tracker && (s.draft || s.merged)))
            && !match item.status() {
                "Open" => s.open,
                "Draft" => s.draft && !tracker,
                "Closed" => s.closed,
                "Merged" => s.merged && !tracker,
                _ => true,
            }
        {
            return false;
        }
        let now = Local::now();
        let start = match self.time.as_str() {
            "today" => Local
                .with_ymd_and_hms(now.year(), now.month(), now.day(), 0, 0, 0)
                .single()
                .map(|d| d.timestamp_millis())
                .unwrap_or(0),
            "7d" => now.timestamp_millis() - 7 * 86400000,
            "30d" => now.timestamp_millis() - 30 * 86400000,
            _ => 0,
        };
        if start > 0 && item.updated_ms() < start {
            return false;
        }
        let text = format!(
            "{} {} {} {} {} {}",
            item.title,
            item.reference(),
            item.number,
            item.repo,
            item.team_name,
            item.labels
                .iter()
                .map(|l| l.name.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        )
        .to_lowercase();
        search
            .split_whitespace()
            .all(|word| text.contains(&word.to_lowercase()))
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Seen {
    pub seeded: bool,
    pub items: BTreeMap<String, i64>,
}
impl Seen {
    pub fn unseen(&self, item: &Item) -> bool {
        self.seeded
            && self
                .items
                .get(&item.key())
                .is_none_or(|at| item.updated_ms() > *at)
    }
    pub fn mark(&mut self, item: &Item) {
        let old = self.items.entry(item.key()).or_default();
        *old = (*old).max(item.updated_ms());
    }
    pub fn seed(&mut self, items: &[Item]) {
        if !self.seeded && !items.is_empty() {
            for item in items {
                self.mark(item);
            }
            self.seeded = true;
        }
    }
}
/// What the filter menu sets for one project.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectFilters {
    pub filters: Filters,
    pub hidden_linear_teams: Vec<String>,
    pub hidden_jira_projects: Vec<String>,
    /// The workspace's projects when this was saved. One added since is not
    /// in `filters.hidden_projects` and still must start filtered out.
    pub projects: Vec<String>,
}
/// The projects an Inbox opened in `cwd` filters out: every other one.
pub fn other_projects(projects: &[PathBuf], cwd: &Path) -> Vec<String> {
    projects
        .iter()
        .filter(|project| project.as_path() != cwd)
        .map(|project| project.to_string_lossy().into_owned())
        .collect()
}
/// The file tree's width until it is dragged.
pub const DIFF_TREE_WIDTH: f32 = 300.;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewState {
    pub source: String,
    /// The filters of the project the Inbox is open in; `project_filters`
    /// keeps every project's own.
    pub filters: Filters,
    pub seen: Seen,
    pub hidden_linear_teams: Vec<String>,
    pub hidden_jira_projects: Vec<String>,
    /// The monday.com boards the Inbox lists, beside those projects bind.
    pub monday_boards: Vec<String>,
    pub list_width: f32,
    /// Width of the pull request's file tree.
    pub diff_tree_width: f32,
    /// Each project's filters, by the key of its path.
    pub project_filters: BTreeMap<String, ProjectFilters>,
    /// The authors listed first in the author filter, by source. A team is
    /// the same in every project, so pins are not kept per project.
    pub pinned_authors: BTreeMap<String, Vec<String>>,
}
impl Default for ViewState {
    fn default() -> Self {
        Self {
            source: "github".into(),
            filters: Filters::default(),
            seen: Seen::default(),
            hidden_linear_teams: vec![],
            hidden_jira_projects: vec![],
            monday_boards: vec![],
            list_width: 280.,
            diff_tree_width: DIFF_TREE_WIDTH,
            project_filters: BTreeMap::new(),
            pinned_authors: BTreeMap::new(),
        }
    }
}
impl ViewState {
    /// The authors pinned in the author filter of `source`.
    pub fn pinned_authors(&self, source: &str) -> &[String] {
        self.pinned_authors.get(source).map_or(&[], Vec::as_slice)
    }
    /// Pins `login` in the author filter of `source`, or unpins it.
    pub fn toggle_pinned_author(&mut self, source: &str, login: &str) {
        let pins = self.pinned_authors.entry(source.to_owned()).or_default();
        if let Some(ix) = pins.iter().position(|pin| pin == login) {
            pins.remove(ix);
        } else {
            pins.push(login.to_owned());
        }
        if pins.is_empty() {
            self.pinned_authors.remove(source);
        }
    }
    /// Makes the filters of the project at `cwd` the current ones. A project
    /// opened for the first time starts from the defaults, scoped to itself.
    pub fn open_project(&mut self, cwd: &Path, projects: &[PathBuf]) {
        let key = crate::files::path_key(&cwd.to_string_lossy());
        let others = other_projects(projects, cwd);
        match self.project_filters.get(&key).cloned() {
            Some(saved) => {
                self.filters = saved.filters;
                self.hidden_linear_teams = saved.hidden_linear_teams;
                self.hidden_jira_projects = saved.hidden_jira_projects;
                for project in others {
                    if !saved.projects.contains(&project)
                        && !self.filters.hidden_projects.contains(&project)
                    {
                        self.filters.hidden_projects.push(project);
                    }
                }
            }
            None => {
                // Filters saved before each project had its own go to the
                // first project opened.
                if !self.project_filters.is_empty() {
                    self.filters = Filters::default();
                    self.hidden_linear_teams.clear();
                    self.hidden_jira_projects.clear();
                }
                self.filters.hidden_projects = others;
            }
        }
        self.remember_project(cwd, projects);
    }
    /// Records the current filters as those of the project at `cwd`.
    pub fn remember_project(&mut self, cwd: &Path, projects: &[PathBuf]) {
        self.project_filters.insert(
            crate::files::path_key(&cwd.to_string_lossy()),
            ProjectFilters {
                filters: self.filters.clone(),
                hidden_linear_teams: self.hidden_linear_teams.clone(),
                hidden_jira_projects: self.hidden_jira_projects.clone(),
                projects: projects
                    .iter()
                    .map(|project| project.to_string_lossy().into_owned())
                    .collect(),
            },
        );
    }
    pub fn fetch_scope(&self, projects: &[PathBuf]) -> String {
        let mut paths = projects
            .iter()
            .map(|p| crate::files::path_key(&p.to_string_lossy()))
            .collect::<Vec<_>>();
        paths.sort();
        paths.dedup();
        let mut teams = self.hidden_linear_teams.clone();
        teams.sort();
        let mut jira = self.hidden_jira_projects.clone();
        jira.sort();
        let mut monday = self.monday_boards.clone();
        monday.sort();
        format!(
            "{}:{}:{}:{}:{}:{}",
            self.filters.assigned_to_me,
            self.filters.fetch_state(),
            paths.join("|"),
            teams.join(","),
            jira.join(","),
            monday.join(",")
        )
    }
    pub fn load(store: &Store) -> Self {
        if let Some(state) = store
            .setting("native-inbox-state")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
        {
            return state;
        }
        let desktop = store
            .data_dir()
            .map(DesktopPreferences::load)
            .unwrap_or_default();
        let mut state = Self::default();
        if let Some(source) = desktop
            .get("monocode.inboxSource")
            .filter(|s| PROVIDERS.contains(s))
        {
            state.source = source.into();
        }
        if let Some(filters) = desktop
            .json("monocode.inboxFilters")
            .and_then(|v| serde_json::from_value(v).ok())
        {
            state.filters = filters;
        }
        if let Some(seen) = desktop.json("monocode.inboxSeen") {
            state.seen = serde_json::from_value(seen.clone()).unwrap_or_else(|_| Seen {
                seeded: true,
                items: serde_json::from_value(seen).unwrap_or_default(),
            });
        }
        state.hidden_linear_teams = desktop
            .json("monocode.linearHiddenTeams")
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        state.hidden_jira_projects = desktop
            .json("monocode.jiraHiddenProjects")
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        state
    }
    pub fn save(&self, store: &Store) -> Result<(), String> {
        store.save_setting(
            "native-inbox-state",
            &serde_json::to_string(self).map_err(|e| e.to_string())?,
        )
    }
}
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub items: Vec<Item>,
    pub errors: BTreeMap<String, String>,
    /// Per provider, why some projects are missing while others still
    /// listed items (e.g. a repository the signed-in account cannot see).
    pub warnings: BTreeMap<String, String>,
    pub connections: BTreeMap<String, Status>,
    pub linear_teams: Vec<OptionRow>,
    pub jira_projects: Vec<OptionRow>,
    /// Every monday.com board the user can see, for picking which to follow.
    pub monday_boards: Vec<OptionRow>,
}

/// The earlier desktop app's InboxNotificationTracker: provider baselines and revisions are
/// separate from the user's read state. Startup and query changes never
/// trigger automations for an existing backlog.
#[derive(Default)]
pub struct NotificationTracker {
    revisions: HashMap<String, i64>,
    primed: HashSet<String>,
    scope: Option<String>,
}
impl NotificationTracker {
    pub fn observe(&mut self, snapshot: &Snapshot, scope: String) -> Vec<Item> {
        if self.scope.as_ref() != Some(&scope) {
            self.primed.clear();
        }
        self.scope = Some(scope);
        let mut appeared = vec![];
        for item in &snapshot.items {
            if snapshot.errors.contains_key(&item.provider) {
                continue;
            }
            let at = item.updated_ms();
            if at == 0 {
                continue;
            }
            let project = match item.provider.as_str() {
                "linear" if !item.project_id.is_empty() => {
                    format!("linear:project:{}", item.project_id)
                }
                "linear" => format!("linear:team:{}:unassigned", item.team_id),
                "jira" => format!(
                    "jira:{}:project:{}",
                    item.url
                        .split('/')
                        .nth(2)
                        .unwrap_or("unknown")
                        .to_lowercase(),
                    if item.team_id.is_empty() {
                        &item.repo
                    } else {
                        &item.team_id
                    }
                ),
                "monday" => format!("monday:board:{}", item.project_id),
                _ if !item.project_path.is_empty() => crate::files::path_key(&item.project_path),
                _ => format!("{}:{}", item.provider, item.repo.to_lowercase()),
            };
            let id = if item.id.is_empty() {
                item.number.to_string()
            } else {
                item.id.clone()
            };
            let key = format!("{project}:{}:{id}", item.kind);
            let previous = self.revisions.get(&key).copied();
            if self.primed.contains(&item.provider) && previous.is_none() {
                appeared.push(item.clone());
            }
            self.revisions.insert(key, previous.unwrap_or(0).max(at));
        }
        for provider in PROVIDERS {
            if !snapshot.errors.contains_key(provider) {
                self.primed.insert(provider.into());
            }
        }
        appeared
    }
}

#[derive(Clone)]
pub struct Service {
    pub data_dir: PathBuf,
    pub cwd: PathBuf,
}
/// Pairs each repository with one checkout to fetch it through. Several
/// checkouts of the same repository share its rows, so the active checkout
/// goes first and keeps them when the inbox is scoped to it.
/// How many provider calls run at once.
const PARALLEL: usize = 8;

/// Runs `run` on every job, a few at a time, and returns the results in the
/// jobs' order.
fn parallel<T: Sync, R: Send>(jobs: &[T], run: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let mut results = Vec::with_capacity(jobs.len());
    for batch in jobs.chunks(PARALLEL) {
        std::thread::scope(|scope| {
            let workers: Vec<_> = batch.iter().map(|job| scope.spawn(|| run(job))).collect();
            for worker in workers {
                match worker.join() {
                    Ok(result) => results.push(result),
                    Err(panic) => std::panic::resume_unwind(panic),
                }
            }
        });
    }
    results
}

/// A checkout's GitHub repositories. Asking GitHub takes most of a second
/// and the answer only changes when a remote does, so it is kept a while.
fn github_repositories(project: &Path) -> Result<Vec<String>, String> {
    const KEEP: std::time::Duration = std::time::Duration::from_secs(600);
    type Known = HashMap<PathBuf, (std::time::Instant, Vec<String>)>;
    static KNOWN: std::sync::Mutex<Option<Known>> = std::sync::Mutex::new(None);
    let known = |project: &Path| {
        let known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        let (at, repos) = known.as_ref()?.get(project)?;
        (at.elapsed() < KEEP).then(|| repos.clone())
    };
    if let Some(repos) = known(project) {
        return Ok(repos);
    }
    let repos = github::git_github_repositories_for(project)?;
    KNOWN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(
            project.to_path_buf(),
            (std::time::Instant::now(), repos.clone()),
        );
    Ok(repos)
}

/// The provider's answer for a folder that is not one of its checkouts.
fn not_a_provider_checkout(error: &str) -> bool {
    let error = error.to_lowercase();
    [
        "no git remotes",
        "known github host",
        "not a git repository",
        "could not read git remotes",
        "remote matches the configured",
    ]
    .iter()
    .any(|benign| error.contains(benign))
}

/// The rows of the author filter: pinned authors first, then the other
/// choices, each part sorted. A pin stays listed even when no loaded item
/// names it. `query` keeps the logins that contain it, case ignored.
pub fn author_rows(
    choices: std::collections::BTreeSet<String>,
    pinned: &[String],
    query: &str,
) -> Vec<(String, bool)> {
    let query = query.trim().to_lowercase();
    let pinned: std::collections::BTreeSet<&String> = pinned.iter().collect();
    let shown = |login: &str| query.is_empty() || login.to_lowercase().contains(&query);
    let mut rows: Vec<(String, bool)> = (pinned.iter())
        .filter(|login| shown(login))
        .map(|login| ((*login).clone(), true))
        .collect();
    rows.extend(
        (choices.into_iter())
            .filter(|login| !pinned.contains(login) && shown(login))
            .map(|login| (login, false)),
    );
    rows
}

fn repo_checkouts<'a>(
    projects: &'a [PathBuf],
    cwd: &Path,
    mut repos: impl FnMut(&Path) -> Option<Vec<String>>,
) -> Vec<(&'a PathBuf, String)> {
    let mut ordered = projects.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|project| project.as_path() != cwd);
    let mut visited = HashSet::new();
    let mut checkouts = vec![];
    for project in ordered {
        for repo in repos(project).unwrap_or_default() {
            if visited.insert(repo.to_lowercase()) {
                checkouts.push((project, repo));
            }
        }
    }
    checkouts
}
fn convert<T: Serialize, U: DeserializeOwned>(value: T) -> Result<U, String> {
    serde_json::from_value(serde_json::to_value(value).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}
impl Service {
    pub fn status(&self, provider: &str) -> Result<Status, String> {
        match provider {
            "linear" => convert(linear::linear_status(self.data_dir.clone())?),
            "jira" => convert(jira::jira_status(self.data_dir.clone())?),
            "monday" => monday::monday_status(self.data_dir.clone()),
            "gitlab" => convert(gitlab::gitlab_status(self.data_dir.clone())?),
            "azuredevops" => convert(azure_devops::azure_devops_status(self.data_dir.clone())?),
            _ => {
                let installed = crate::scm::resolve_gui_binary("gh").is_some();
                // When the project selected a specific GitHub account, check
                // that account on its host without falling back to another.
                let authenticated = installed
                    && if let Some(account) = crate::github_auth::project_account_for(&self.cwd) {
                        run_gh(
                            &self.cwd,
                            &["auth", "status", "--hostname", &account.host],
                            true,
                        )
                        .is_ok()
                    } else {
                        // github.com, or a GitHub Enterprise host the project's remotes use.
                        run_gh(
                            &self.cwd,
                            &["auth", "status", "--active", "--hostname", "github.com"],
                            true,
                        )
                        .is_ok()
                            || crate::scm::github_enterprise_authenticated(&self.cwd)
                    };
                Ok(Status {
                    installed,
                    authenticated,
                    connected: authenticated,
                    ..Default::default()
                })
            }
        }
    }
    pub fn connect(
        &self,
        provider: &str,
        url: String,
        email: String,
        token: String,
    ) -> Result<Status, String> {
        match provider {
            "linear" => convert(linear::linear_set_token(self.data_dir.clone(), token)?),
            "monday" => monday::monday_set_token(self.data_dir.clone(), token),
            "jira" => convert(jira::jira_set_config(
                self.data_dir.clone(),
                url,
                email,
                token,
            )?),
            "gitlab" => convert(gitlab::gitlab_set_config(
                self.data_dir.clone(),
                url,
                token,
            )?),
            "azuredevops" => convert(azure_devops::azure_devops_set_config(
                self.data_dir.clone(),
                url,
                token,
            )?),
            _ => self.status("github"),
        }
    }
    pub fn list(&self, projects: &[PathBuf], state: &ViewState) -> Snapshot {
        let mut snapshot = Snapshot::default();
        let limit = if state.filters.fetch_state() == "all" {
            100
        } else {
            40
        };
        for provider in PROVIDERS {
            let status = match self.status(provider) {
                Ok(status) => status,
                Err(error) => {
                    snapshot.errors.insert(provider.into(), error);
                    continue;
                }
            };
            let connected = status.connected;
            snapshot.connections.insert(provider.into(), status);
            if !connected {
                continue;
            }
            let result: Result<Vec<Item>, String> = (|| {
                if provider == "linear" {
                    let teams = linear::linear_list_teams(self.data_dir.clone())?;
                    let visible = teams
                        .iter()
                        .filter(|t| !state.hidden_linear_teams.contains(&t.id))
                        .map(|t| t.id.clone())
                        .collect::<Vec<_>>();
                    snapshot.linear_teams = convert(teams)?;
                    if !state.hidden_linear_teams.is_empty() && visible.is_empty() {
                        return Ok(vec![]);
                    }
                    return convert(linear::linear_list_issues(
                        self.data_dir.clone(),
                        state.filters.assigned_to_me,
                        state.filters.fetch_state().into(),
                        if state.hidden_linear_teams.is_empty() {
                            vec![]
                        } else {
                            visible
                        },
                        Some(limit),
                    )?);
                }
                if provider == "monday" {
                    snapshot.monday_boards =
                        monday::monday_list_boards(self.data_dir.clone(), false)?;
                    let boards = monday::inbox_boards(&state.monday_boards, projects);
                    return monday::monday_list_items(
                        self.data_dir.clone(),
                        &boards,
                        state.filters.assigned_to_me,
                        state.filters.fetch_state(),
                        limit as usize,
                    );
                }
                if provider == "jira" {
                    let projects = jira::jira_list_projects(self.data_dir.clone())?;
                    let visible = projects
                        .iter()
                        .filter(|p| !state.hidden_jira_projects.contains(&p.id))
                        .map(|p| p.id.clone())
                        .collect::<Vec<_>>();
                    snapshot.jira_projects = convert(projects)?;
                    if !state.hidden_jira_projects.is_empty() && visible.is_empty() {
                        return Ok(vec![]);
                    }
                    return convert(jira::jira_list_issues(
                        self.data_dir.clone(),
                        state.filters.assigned_to_me,
                        state.filters.fetch_state().into(),
                        if state.hidden_jira_projects.is_empty() {
                            vec![]
                        } else {
                            visible
                        },
                        Some(limit),
                    )?);
                }
                let mut items = Vec::new();
                if state.filters.assigned_to_me && provider != "github" {
                    for kind in ["issue", "pr"] {
                        let rows: Vec<Item> = if provider == "gitlab" {
                            convert(gitlab::gitlab_list_todos(
                                self.data_dir.clone(),
                                kind.into(),
                                Some(limit),
                            )?)?
                        } else {
                            convert(azure_devops::azure_devops_list_todos(
                                self.data_dir.clone(),
                                kind.into(),
                                Some(limit),
                            )?)?
                        };
                        items.extend(rows.into_iter().map(|mut item| {
                            item.provider = provider.into();
                            item
                        }));
                    }
                    return Ok(items);
                }
                // Each project's repository, then each repository's issues and
                // pull requests, are separate calls to the provider: run them
                // side by side, or a dozen projects take a dozen times as long.
                let resolved = parallel(projects, |project| match provider {
                    "github" => github_repositories(project),
                    "gitlab" => gitlab::gitlab_repo(
                        self.data_dir.clone(),
                        project.to_string_lossy().into_owned(),
                    )
                    .map(|r| vec![r]),
                    _ => azure_devops::azure_devops_repo(
                        self.data_dir.clone(),
                        project.to_string_lossy().into_owned(),
                    )
                    .map(|r| vec![r]),
                });
                // A project without a remote on this provider is simply not
                // in the inbox; any other failure (no access, signed in as
                // another account) must be said, not shown as an empty list.
                let unresolved = projects
                    .iter()
                    .zip(&resolved)
                    .filter_map(|(project, resolved)| {
                        let error = resolved.as_ref().err()?;
                        (!not_a_provider_checkout(error)).then(|| {
                            let name = project
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| project.to_string_lossy().into_owned());
                            format!("{name}: {error}")
                        })
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                let checkouts = repo_checkouts(projects, &self.cwd, |project| {
                    let at = projects.iter().position(|p| p.as_path() == project)?;
                    resolved[at].clone().ok()
                });
                let jobs: Vec<(&PathBuf, &str, &str)> = checkouts
                    .iter()
                    .flat_map(|(project, repo)| {
                        ["issue", "pr"].map(|kind| (*project, repo.as_str(), kind))
                    })
                    .collect();
                let fetched = parallel(
                    &jobs,
                    |(project, repo, kind)| -> Result<Vec<Item>, String> {
                        Ok(match provider {
                            "github" => convert(github::git_github_work_items_for(
                                project,
                                repo,
                                kind,
                                state.filters.assigned_to_me,
                                state.filters.fetch_state(),
                                "",
                                limit,
                            )?)?,
                            "gitlab" => convert(gitlab::gitlab_list_work_items(
                                self.data_dir.clone(),
                                project.to_string_lossy().into_owned(),
                                (*kind).into(),
                                false,
                                state.filters.fetch_state().into(),
                                Some(limit),
                            )?)?,
                            _ => convert(azure_devops::azure_devops_list_work_items(
                                self.data_dir.clone(),
                                project.to_string_lossy().into_owned(),
                                (*kind).into(),
                                false,
                                state.filters.fetch_state().into(),
                                Some(limit),
                            )?)?,
                        })
                    },
                );
                let mut first_error: Option<String> = None;
                for ((project, _, _), fetched) in jobs.iter().zip(fetched) {
                    // One kind failing (e.g. a repository with issues
                    // disabled) must not hide the other kind's rows.
                    let rows = match fetched {
                        Ok(rows) => rows,
                        Err(error) => {
                            first_error.get_or_insert(error);
                            continue;
                        }
                    };
                    items.extend(rows.into_iter().map(|mut item| {
                        item.provider = provider.into();
                        item.project_path = project.to_string_lossy().into_owned();
                        item
                    }));
                }
                if items.is_empty() {
                    if !unresolved.is_empty() {
                        return Err(unresolved);
                    }
                    if let Some(error) = first_error {
                        return Err(error);
                    }
                } else if !unresolved.is_empty() {
                    snapshot.warnings.insert(provider.into(), unresolved);
                }
                Ok(items)
            })();
            match result {
                Ok(items) => snapshot.items.extend(items),
                Err(error) => {
                    snapshot.errors.insert(provider.into(), error);
                }
            }
        }
        snapshot.items.sort_by(|a, b| {
            b.updated_ms()
                .cmp(&a.updated_ms())
                .then_with(|| a.title.cmp(&b.title))
        });
        let mut seen = HashSet::new();
        snapshot.items.retain(|i| seen.insert(i.key()));
        snapshot
    }
    pub fn details(&self, item: &Item) -> Result<Details, String> {
        match item.provider.as_str() {
            "linear" => convert(linear::linear_issue_details(
                self.data_dir.clone(),
                item.id.clone(),
            )?),
            "monday" => monday::monday_item_details(item.id.clone()),
            "jira" => convert(jira::jira_issue_details(
                self.data_dir.clone(),
                item.identifier.clone(),
            )?),
            "gitlab" => convert(gitlab::gitlab_work_item_details(
                self.data_dir.clone(),
                item.repo.clone(),
                item.kind.clone(),
                item.number,
            )?),
            "azuredevops" => convert(azure_devops::azure_devops_work_item_details(
                self.data_dir.clone(),
                item.repo.clone(),
                item.kind.clone(),
                item.number,
            )?),
            _ => convert(github::git_github_work_item_details_for(
                self.project(item),
                &item.repo,
                &item.kind,
                item.number,
            )?),
        }
    }
    fn project<'a>(&'a self, item: &'a Item) -> &'a Path {
        if item.project_path.is_empty() {
            &self.cwd
        } else {
            Path::new(&item.project_path)
        }
    }
    pub fn thread(&self, item: &Item) -> Result<Thread, String> {
        match item.provider.as_str() {
            "linear" => convert(linear::linear_issue_thread(
                self.data_dir.clone(),
                item.id.clone(),
            )?),
            "monday" => monday::monday_item_thread(item.id.clone()),
            "jira" => convert(jira::jira_issue_thread(
                self.data_dir.clone(),
                item.identifier.clone(),
            )?),
            "gitlab" => convert(gitlab::gitlab_work_item_thread(
                self.data_dir.clone(),
                item.repo.clone(),
                item.kind.clone(),
                item.number,
            )?),
            "azuredevops" => convert(azure_devops::azure_devops_work_item_thread(
                self.data_dir.clone(),
                item.repo.clone(),
                item.kind.clone(),
                item.number,
            )?),
            _ => convert(github::git_github_work_item_thread_for(
                self.project(item),
                &item.repo,
                &item.kind,
                item.number,
            )?),
        }
    }
    pub fn comment(&self, item: &Item, body: String, reply_to: String) -> Result<String, String> {
        match item.provider.as_str() {
            "linear" => {
                linear::linear_issue_comment(self.data_dir.clone(), item.id.clone(), body, reply_to)
            }
            "monday" => monday::monday_item_comment(item.id.clone(), body),
            "jira" => {
                jira::jira_issue_comment(self.data_dir.clone(), item.identifier.clone(), body)
            }
            "gitlab" => gitlab::gitlab_work_item_comment(
                self.data_dir.clone(),
                item.repo.clone(),
                item.kind.clone(),
                item.number,
                body,
            ),
            "azuredevops" => azure_devops::azure_devops_work_item_comment(
                self.data_dir.clone(),
                item.repo.clone(),
                item.kind.clone(),
                item.number,
                body,
            ),
            _ => github::git_github_work_item_comment_for(
                self.project(item),
                &item.repo,
                &item.kind,
                item.number,
                &body,
                &reply_to,
            ),
        }
    }
    pub fn diff(&self, item: &Item) -> Result<Diff, String> {
        self.diff_context(item, false)
    }
    pub fn diff_context(&self, item: &Item, full_context: bool) -> Result<Diff, String> {
        match item.provider.as_str() {
            "gitlab" => convert(gitlab::gitlab_mr_diff(
                self.data_dir.clone(),
                item.repo.clone(),
                item.number,
            )?),
            "azuredevops" => convert(azure_devops::azure_devops_mr_diff(
                self.data_dir.clone(),
                item.repo.clone(),
                item.number,
            )?),
            "github" => convert(github::git_github_pr_diff_for(
                self.project(item),
                &item.repo,
                item.number,
                full_context,
            )?),
            _ => Err("This issue has no pull request diff".into()),
        }
    }
    pub fn checks(&self, item: &Item) -> Result<Checks, String> {
        convert(github::git_github_pr_checks_for(
            self.project(item),
            &item.repo,
            item.number,
        )?)
    }
    pub fn action(&self, item: &Item, action: &str) -> Result<Item, String> {
        let mut updated: Item = convert(github::git_github_pr_action_for(
            self.project(item),
            &item.repo,
            item.number,
            action,
        )?)?;
        updated.provider = item.provider.clone();
        updated.project_path = item.project_path.clone();
        Ok(updated)
    }
}
pub(super) fn run_git(root: &Path, args: &[&str]) -> Result<String, String> {
    run_command("git", root, args, true)
}
/// githubWorkItem: one GitHub issue or pull request a message links to,
/// looked up with `gh` from `cwd` (any folder, when the session's is gone).
pub fn github_work_item(cwd: &Path, repo: &str, kind: &str, number: i64) -> Result<Item, String> {
    let mut item: Item = convert(github::git_github_work_item_for(
        &gh_root(cwd),
        repo,
        kind,
        number,
    )?)?;
    item.provider = "github".into();
    Ok(item)
}
/// githubWorkItemDetails for [`github_work_item`]'s item.
pub fn github_work_item_details(
    cwd: &Path,
    repo: &str,
    kind: &str,
    number: i64,
) -> Result<Details, String> {
    convert(github::git_github_work_item_details_for(
        &gh_root(cwd),
        repo,
        kind,
        number,
    )?)
}
fn gh_root(cwd: &Path) -> PathBuf {
    let cwd = crate::scm::expand_home(cwd);
    if cwd.is_dir() {
        cwd
    } else {
        crate::scm::shell::dirs_home()
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
    }
}
pub(super) fn run_gh(root: &Path, args: &[&str], allow_empty: bool) -> Result<String, String> {
    run_command("gh", root, args, allow_empty)
}
fn run_command(
    program: &str,
    root: &Path,
    args: &[&str],
    allow_empty: bool,
) -> Result<String, String> {
    let stdout = run_command_raw(program, root, args)?.trim().to_owned();
    if stdout.is_empty() && !allow_empty {
        Err(format!("{program} returned no output"))
    } else {
        Ok(stdout)
    }
}
/// The command's output exactly as written, for file contents, where leading
/// blank lines and the last newline are part of the answer.
pub(super) fn run_gh_raw(root: &Path, args: &[&str]) -> Result<String, String> {
    run_command_raw("gh", root, args)
}
pub(super) fn run_git_raw(root: &Path, args: &[&str]) -> Result<String, String> {
    run_command_raw("git", root, args)
}
fn run_command_raw(program: &str, root: &Path, args: &[&str]) -> Result<String, String> {
    let binary = crate::scm::resolve_gui_binary(program).ok_or_else(|| {
        format!(
            "{} is not installed. Install {} and check again.",
            if program == "gh" {
                "GitHub CLI (`gh`)"
            } else {
                program
            },
            program
        )
    })?;
    let mut command = Command::new(binary);
    command
        .current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_PAGER", "cat")
        .env("GIT_PAGER", "cat");
    crate::scm::shell::apply_gui_env(&mut command);
    let applied = if program == "gh" {
        let applied = crate::github_auth::apply_gh_auth(&mut command, root, None)?;
        command.args(args);
        applied
    } else if program == "git"
        && matches!(
            args.first().copied(),
            Some("push" | "pull" | "fetch" | "clone")
        )
    {
        let remote_auth = crate::github_auth::prepare_git_remote_auth(&mut command, root, args)?;
        command.args(&remote_auth.config_args);
        command.args(args);
        remote_auth.applied
    } else {
        command.args(args);
        None
    };
    crate::process::configure_child(&mut command);
    let output = crate::process::output(&mut command).map_err(|e| {
        crate::github_auth::sanitize_optional_error(applied.as_ref(), e.to_string())
    })?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let message = if stderr.is_empty() {
            stdout.trim().to_owned()
        } else {
            stderr
        };
        return Err(crate::github_auth::sanitize_optional_error(
            applied.as_ref(),
            message,
        ));
    }
    Ok(stdout)
}

#[cfg(test)]
mod notification_tests {
    use super::*;

    #[test]
    fn each_project_keeps_its_own_filters() {
        let (a, b, c) = (
            PathBuf::from("/work/a"),
            PathBuf::from("/work/b"),
            PathBuf::from("/work/c"),
        );
        let projects = vec![a.clone(), b.clone()];
        // Filters saved before they were per project go to the first project.
        let mut state = ViewState::default();
        state.filters.time = "7d".into();
        state.hidden_linear_teams = vec!["web".into()];
        state.open_project(&a, &projects);
        assert_eq!(state.filters.time, "7d");
        assert_eq!(state.filters.hidden_projects, vec!["/work/b".to_string()]);

        // Another project starts from the defaults, scoped to itself.
        state.open_project(&b, &projects);
        assert_eq!(state.filters.time, "all");
        assert!(state.hidden_linear_teams.is_empty());
        assert_eq!(state.filters.hidden_projects, vec!["/work/a".to_string()]);
        state.filters.assigned_to_me = true;
        state.filters.hidden_projects.clear();
        state.remember_project(&b, &projects);

        // Going back brings the first project's filters, and they survive a
        // save and load.
        state.open_project(&a, &projects);
        assert_eq!(state.filters.time, "7d");
        assert!(!state.filters.assigned_to_me);
        assert_eq!(state.hidden_linear_teams, vec!["web".to_string()]);
        let mut state: ViewState =
            serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();

        // A project added since stays filtered out of the one that showed
        // every project it knew.
        let projects = vec![a.clone(), b.clone(), c];
        state.open_project(&b, &projects);
        assert!(state.filters.assigned_to_me);
        assert_eq!(state.filters.hidden_projects, vec!["/work/c".to_string()]);
    }

    #[test]
    fn only_missing_remotes_are_quietly_left_out() {
        assert!(not_a_provider_checkout("no git remotes found"));
        assert!(not_a_provider_checkout(
            "none of the git remotes configured for this repository point to a known GitHub host"
        ));
        assert!(not_a_provider_checkout(
            "No GitLab remote matches the configured host"
        ));
        assert!(!not_a_provider_checkout(
            "GraphQL: Could not resolve to a Repository with the name 'acme/app'. (repository)"
        ));
    }

    fn item(number: i64, provider: &str) -> Item {
        Item {
            provider: provider.into(),
            kind: "issue".into(),
            repo: "acme/app".into(),
            number,
            id: number.to_string(),
            updated_at: "2026-10-21T10:00:00Z".into(),
            ..Item::default()
        }
    }
    fn snapshot(items: Vec<Item>) -> Snapshot {
        Snapshot {
            items,
            ..Snapshot::default()
        }
    }

    #[test]
    fn first_baseline_and_existing_revisions_never_appear() {
        let mut tracker = NotificationTracker::default();
        assert!(tracker
            .observe(&snapshot(vec![item(1, "github")]), "scope".into())
            .is_empty());
        let mut updated = item(1, "github");
        updated.updated_at = "2026-10-21T11:00:00Z".into();
        let appeared = tracker.observe(&snapshot(vec![updated, item(2, "github")]), "scope".into());
        assert_eq!(
            appeared.iter().map(|i| i.number).collect::<Vec<_>>(),
            vec![2]
        );
        assert!(tracker
            .observe(&snapshot(vec![item(2, "github")]), "scope".into())
            .is_empty());
    }

    #[test]
    fn failed_provider_has_its_own_successful_baseline() {
        let mut tracker = NotificationTracker::default();
        let mut failed = snapshot(vec![item(1, "linear")]);
        failed.errors.insert("linear".into(), "offline".into());
        assert!(tracker.observe(&failed, "scope".into()).is_empty());
        assert!(tracker
            .observe(&snapshot(vec![item(2, "linear")]), "scope".into())
            .is_empty());
        let appeared = tracker.observe(
            &snapshot(vec![item(2, "linear"), item(3, "linear")]),
            "scope".into(),
        );
        assert_eq!(appeared.len(), 1);
        assert_eq!(appeared[0].number, 3);
    }

    #[test]
    fn changing_query_baselines_new_scope_without_forgetting_known_items() {
        let mut tracker = NotificationTracker::default();
        assert!(tracker
            .observe(&snapshot(vec![item(1, "github")]), "one".into())
            .is_empty());
        assert!(tracker
            .observe(&snapshot(vec![item(2, "github")]), "two".into())
            .is_empty());
        assert!(tracker
            .observe(
                &snapshot(vec![item(1, "github"), item(2, "github")]),
                "two".into()
            )
            .is_empty());
        assert_eq!(
            tracker
                .observe(&snapshot(vec![item(3, "github")]), "two".into())
                .len(),
            1
        );
    }

    #[test]
    fn seen_keys_match_desktop_identity_rules() {
        let mut github = item(12, "github");
        github.url = "https://GitHub.com/Acme/App/pull/12/".into();
        assert_eq!(github.key(), "github:acme/app:issue:12");
        let mut linear = item(7, "linear");
        linear.id = "stable-id".into();
        linear.identifier = "MON-7".into();
        assert_eq!(linear.key(), "linear:mon-7");
    }

    #[test]
    fn two_checkouts_of_one_repository_fetch_it_through_the_active_one() {
        let first = PathBuf::from("/work/app");
        let second = PathBuf::from("/work/app-review");
        let other = PathBuf::from("/work/site");
        let projects = [first.clone(), second.clone(), other.clone()];
        let repos = |project: &Path| {
            Some(vec![if project == other {
                "acme/site".to_string()
            } else {
                "Acme/App".to_string()
            }])
        };
        for (cwd, owner) in [(&first, &first), (&second, &second), (&other, &first)] {
            let checkouts = repo_checkouts(&projects, cwd, repos);
            assert_eq!(checkouts.len(), 2, "each repository is fetched once");
            assert!(
                checkouts
                    .iter()
                    .any(|(project, repo)| *project == owner && repo == "Acme/App"),
                "from {cwd:?}: {checkouts:?}"
            );
        }
    }

    #[test]
    fn author_filter_shows_only_selected_authors() {
        let item = |login: &str| Item {
            provider: "github".into(),
            kind: "pr".into(),
            author: Person {
                login: login.into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut filters = Filters::default();
        assert!(filters.matches(&item("ana"), "github", ""));
        filters.authors = vec!["ana".into()];
        assert!(filters.matches(&item("ana"), "github", ""));
        assert!(!filters.matches(&item("bo"), "github", ""));
        assert!(!filters.matches(&item(""), "github", ""));
    }

    #[test]
    fn pinned_authors_lead_the_rows_even_when_not_loaded() {
        let choices = ["cem", "ana", "bo"].map(String::from).into();
        let pinned = ["zed", "bo"].map(String::from);
        assert_eq!(
            author_rows(choices, &pinned, ""),
            [("bo", true), ("zed", true), ("ana", false), ("cem", false)]
                .map(|(login, pin)| (login.to_string(), pin))
        );
    }

    #[test]
    fn author_rows_keep_the_logins_containing_the_query_case_ignored() {
        let choices = ["Ruhi", "ana", "yucefaruk"].map(String::from).into();
        let pinned = ["faruk-bot".to_string()];
        assert_eq!(
            author_rows(choices, &pinned, " RU "),
            [("faruk-bot", true), ("Ruhi", false), ("yucefaruk", false)]
                .map(|(login, pin)| (login.to_string(), pin))
        );
        assert!(author_rows(Default::default(), &pinned, "nobody").is_empty());
    }

    #[test]
    fn pins_are_kept_per_source_and_toggle_off() {
        let mut state = ViewState::default();
        state.toggle_pinned_author("github", "ana");
        state.toggle_pinned_author("github", "bo");
        assert_eq!(state.pinned_authors("github"), ["ana", "bo"]);
        assert!(state.pinned_authors("gitlab").is_empty());
        state.toggle_pinned_author("github", "ana");
        state.toggle_pinned_author("github", "bo");
        assert!(state.pinned_authors.is_empty());
    }

    #[test]
    fn saved_state_without_pins_still_loads() {
        let state: ViewState = serde_json::from_str(r#"{"source":"gitlab"}"#).unwrap();
        assert_eq!(state.source, "gitlab");
        assert!(state.pinned_authors.is_empty());
    }

    #[test]
    fn item_without_author_deserializes_with_empty_author() {
        let item: Item = serde_json::from_str(
            r#"{"provider":"github","kind":"pr","number":42,"title":"Old cached item"}"#,
        )
        .unwrap();
        assert_eq!(item.author, Person::default());
        assert!(item.author.login.is_empty());
        assert!(item.author.avatar_url.is_empty());
    }

    #[test]
    fn provider_work_items_carry_author_through_convert() {
        let gh = github::GitHubWorkItem {
            kind: "pr".into(),
            number: 120,
            title: "Show author".into(),
            url: "https://github.com/acme/app/pull/120".into(),
            state: "open".into(),
            state_reason: String::new(),
            created_at: String::new(),
            updated_at: String::new(),
            labels: vec![],
            author: Person {
                login: "octocat".into(),
                avatar_url: "https://avatars.githubusercontent.com/octocat?s=64".into(),
            },
            assignees: vec![],
            draft: false,
            repo: "acme/app".into(),
        };
        let item: Item = convert(gh).unwrap();
        assert_eq!(
            item.author,
            Person {
                login: "octocat".into(),
                avatar_url: "https://avatars.githubusercontent.com/octocat?s=64".into(),
            }
        );
    }
}
