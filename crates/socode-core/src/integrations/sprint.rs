//! Sprints and the Sprint board's view model, whichever tracker keeps them.
//!
//! Each provider keeps sprints its own way ([`SprintSource`]) and answers
//! through [`SprintTracker`]: the source, its [`Sprint`]s, a sprint's items
//! and the backlog's. A sprint's items become a [`SprintBoard`]: lanes by
//! status label, [`Card`]s and a [`Summary`].
//!
//! The pure parts (view model, the sprint to open) take `today` so tests
//! pin it. The fetching parts ([`load`], [`board_list`], [`board_snapshot`],
//! [`board_schema`]) go through the shared [`Cache`]: a fresh board is never
//! asked for twice, and a failed request falls back to what was last fetched.
use super::{
    roles::words, BoardRoles, BoardSchema, BoardSnapshot, Cache, Container, Group, Provider, Role,
    StatusCell, StatusKey, StatusOption, Tracker, TrackerBinding, TrackerError, WorkItem,
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// How long the board list counts as fresh (new sprint boards appear every
/// sprint, so not longer).
pub const BOARDS_FRESH_MS: u64 = 60 * 60 * 1000;

/// Where a team keeps its sprints. Each shape belongs to one provider
/// ([`SprintSource::provider`]); the saved form (`kind` and its fields) is
/// what `.socode/integrations.json` holds, so a shape is never renamed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SprintSource {
    /// monday dev: a Sprints board (one item per sprint) and a Tasks board
    /// whose `sprint_column` (`board_relation`) links each task to a sprint.
    DevBoards {
        sprints_board: String,
        tasks_board: String,
        sprint_column: String,
    },
    /// One board per sprint, named like `Sprint 14 (16/11 - 30/11)`.
    BoardPerSprint {
        /// The sprint boards. Empty: every board whose name matches the
        /// pattern (in `workspace` when set), so new sprints show up by themselves.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        boards: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workspace: Option<String>,
        /// Where cards wait for a sprint (e.g. `Sprint-Ready`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        backlog_board: Option<String>,
    },
    /// Linear: a team's cycles; issues in no cycle are the backlog.
    LinearCycles { team: String },
    /// GitHub Projects: a project's iteration field; items in no iteration
    /// are the backlog.
    GitHubIterations { project: String, field: String },
    /// Jira: a scrum board's sprints; issues in no open sprint are the
    /// backlog.
    JiraBoard { board: String },
    /// No sprints: the whole board as one kanban, without a backlog (a
    /// GitHub project without an iteration field).
    WholeBoard { provider: Provider, board: String },
}

impl SprintSource {
    /// The tracker that keeps sprints this way.
    pub fn provider(&self) -> Provider {
        match self {
            SprintSource::DevBoards { .. } | SprintSource::BoardPerSprint { .. } => {
                Provider::Monday
            }
            SprintSource::LinearCycles { .. } => Provider::Linear,
            SprintSource::GitHubIterations { .. } => Provider::GitHub,
            SprintSource::JiraBoard { .. } => Provider::Jira,
            SprintSource::WholeBoard { provider, .. } => *provider,
        }
    }

    /// Whether `board` is one of the source's boards (its sprints', its
    /// tasks' or its backlog's).
    pub fn has_board(&self, board: &str) -> bool {
        match self {
            SprintSource::DevBoards {
                sprints_board,
                tasks_board,
                ..
            } => tasks_board == board || sprints_board == board,
            SprintSource::BoardPerSprint {
                boards,
                backlog_board,
                ..
            } => boards.iter().any(|b| b == board) || backlog_board.as_deref() == Some(board),
            SprintSource::LinearCycles { team } => team == board,
            SprintSource::GitHubIterations { project, .. } => project == board,
            SprintSource::JiraBoard { board: own }
            | SprintSource::WholeBoard { board: own, .. } => own == board,
        }
    }

    /// The board backlog cards live on, if any.
    pub fn backlog_board(&self) -> Option<&str> {
        match self {
            SprintSource::DevBoards { tasks_board, .. } => Some(tasks_board),
            SprintSource::BoardPerSprint { backlog_board, .. } => backlog_board.as_deref(),
            SprintSource::LinearCycles { team } => Some(team),
            SprintSource::GitHubIterations { project, .. } => Some(project),
            SprintSource::JiraBoard { board } => Some(board),
            SprintSource::WholeBoard { .. } => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SprintState {
    Planned,
    Active,
    Completed,
}

impl SprintState {
    pub fn label(self) -> &'static str {
        match self {
            SprintState::Planned => "Planned",
            SprintState::Active => "Active",
            SprintState::Completed => "Completed",
        }
    }

    /// By dates alone: running today, over, or ahead (or undated).
    pub fn from_dates(start: Option<NaiveDate>, end: Option<NaiveDate>, today: NaiveDate) -> Self {
        match (start, end) {
            (_, Some(end)) if end < today => SprintState::Completed,
            (Some(start), _) if start <= today && end.is_some() => SprintState::Active,
            (Some(start), None) if start <= today => SprintState::Active,
            _ => SprintState::Planned,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sprint {
    /// The sprint item (dev boards) or the sprint's board.
    pub id: String,
    pub name: String,
    /// The board the sprint is an item of (dev boards) or is (one per sprint).
    pub board_id: String,
    /// `14` in "Sprint 14 (…)".
    pub number: Option<u32>,
    pub start: Option<NaiveDate>,
    pub end: Option<NaiveDate>,
    pub state: SprintState,
    pub goal: Option<String>,
}

impl Sprint {
    /// Days from `today` to the last day, counting today: 1 on the last day,
    /// 0 once over; `None` without an end.
    pub fn days_left(&self, today: NaiveDate) -> Option<i64> {
        let end = self.end?;
        Some(((end - today).num_days() + 1).max(0))
    }
}

/// Oldest first; undated ones last.
pub fn sort_sprints(sprints: &mut [Sprint]) {
    sprints.sort_by_key(|s| (s.start.is_none(), s.start, s.number, s.name.clone()));
}

/// The sprint to open: an active one (the latest started), else the next
/// planned one, else the last completed one.
pub fn active_sprint(sprints: &[Sprint], today: NaiveDate) -> Option<&Sprint> {
    let active = sprints
        .iter()
        .filter(|s| s.state == SprintState::Active)
        .max_by_key(|s| s.start);
    let next = || {
        sprints
            .iter()
            .filter(|s| s.state == SprintState::Planned)
            .min_by_key(|s| {
                (
                    s.start.is_none(),
                    s.start.map(|d| (d - today).num_days().abs()),
                )
            })
    };
    let last = || {
        sprints
            .iter()
            .filter(|s| s.state == SprintState::Completed)
            .max_by_key(|s| s.end)
    };
    active.or_else(next).or_else(last)
}

/// What a tracker that keeps sprints offers the Sprint board. The board
/// sees only this (and [`Tracker`]); each provider maps its own sprints
/// (monday boards, Linear cycles, Jira sprints, GitHub iterations) onto it.
pub trait SprintTracker: Tracker {
    /// The binding's sprint source, else one detected from what the
    /// account holds; `None` when no sprints were found.
    fn sprint_source(
        &self,
        cache: &Cache,
        binding: &TrackerBinding,
        today: NaiveDate,
    ) -> Result<Option<SprintSource>, TrackerError>;

    /// The source's sprints, oldest first.
    fn sprints(
        &self,
        cache: &Cache,
        binding: &TrackerBinding,
        source: &SprintSource,
        refresh: bool,
        today: NaiveDate,
    ) -> Result<Vec<Sprint>, TrackerError>;

    /// A sprint's items, with the schema of the board they are on.
    fn sprint_items(
        &self,
        cache: &Cache,
        source: &SprintSource,
        sprint: &Sprint,
        refresh: bool,
    ) -> Result<BoardSnapshot, TrackerError>;

    /// Cards waiting for a sprint; `None` when the source has no backlog.
    fn backlog_items(
        &self,
        cache: &Cache,
        source: &SprintSource,
        refresh: bool,
    ) -> Result<Option<BoardSnapshot>, TrackerError>;

    /// Moves a card into `target` (`None`: the backlog).
    fn move_to_sprint(
        &self,
        cache: &Cache,
        source: &SprintSource,
        item: &str,
        target: Option<&Sprint>,
    ) -> Result<(), TrackerError>;

    /// Makes a card titled `title` in `sprint` (`None`: the backlog);
    /// answers its id.
    fn create_card(
        &self,
        cache: &Cache,
        source: &SprintSource,
        sprint: Option<&Sprint>,
        title: &str,
    ) -> Result<String, TrackerError>;
}

// ---------------------------------------------------------------------------
// The view model.

/// A label with its color (a priority, a status).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub label: String,
    pub color: Option<String>,
}

/// An item as a card on the Sprint board.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// The tracker the item lives in.
    pub provider: Provider,
    pub id: String,
    pub board_id: String,
    pub title: String,
    pub url: String,
    pub group: Option<Group>,
    /// The status column's cell; `None` is "No status".
    pub status: Option<StatusCell>,
    pub done: bool,
    pub priority: Option<Tag>,
    /// The people column's names (teams included) and user ids.
    pub people: Vec<String>,
    pub people_ids: Vec<String>,
    pub points: Option<f64>,
    pub start: Option<NaiveDate>,
    pub due: Option<NaiveDate>,
    /// Type, epic and module labels (dropdown labels or linked names).
    pub kind: Vec<String>,
    pub epic: Vec<String>,
    pub module: Vec<String>,
    /// The sprint items the card links to (dev boards) and their names.
    pub sprint_ids: Vec<String>,
    pub sprint_name: Option<String>,
    pub subitems: usize,
    pub updated_at: Option<String>,
    /// The GitHub issue or pull request behind a project item.
    pub number: Option<u64>,
}

impl Card {
    /// The id people know the card by: monday's `#1234`, Linear's and
    /// Jira's `ENG-12`, a GitHub issue's `#12` (a draft has none: "Draft").
    pub fn display_id(&self) -> String {
        match self.provider {
            Provider::Monday => format!("#{}", self.id),
            Provider::Linear | Provider::Jira => self.id.clone(),
            Provider::GitHub => self
                .number
                .map_or_else(|| "Draft".into(), |n| format!("#{n}")),
        }
    }

    /// A card just made, before the tracker lists it: its id, title and
    /// status alone.
    pub fn made(
        provider: Provider,
        id: String,
        board_id: String,
        title: String,
        status: Option<StatusCell>,
    ) -> Card {
        Card {
            provider,
            id,
            board_id,
            title,
            url: String::new(),
            group: None,
            status,
            done: false,
            priority: None,
            people: Vec::new(),
            people_ids: Vec::new(),
            points: None,
            start: None,
            due: None,
            kind: Vec::new(),
            epic: Vec::new(),
            module: Vec::new(),
            sprint_ids: Vec::new(),
            sprint_name: None,
            subitems: 0,
            updated_at: None,
            number: None,
        }
    }

    pub fn from_item(
        item: &WorkItem,
        schema: &BoardSchema,
        roles: &BoardRoles,
        done_label: Option<&str>,
    ) -> Card {
        let cell = |role: Role| roles.get(role).and_then(|c| item.cell(c));
        let labels = |role: Role| -> Vec<String> {
            match roles.get(role) {
                Some(column) => match item.cell(column) {
                    Some(cell) => cell.labels().into_iter().map(str::to_owned).collect(),
                    None => item
                        .status(Some(column))
                        .map(|s| vec![s.label.clone()])
                        .unwrap_or_default(),
                },
                None => Vec::new(),
            }
        };
        let status = roles
            .get(Role::Status)
            .and_then(|c| item.status(Some(c)))
            .cloned();
        let done = status
            .as_ref()
            .is_some_and(|s| is_done(&s.label, schema.status_options(&s.column), done_label));
        let priority = roles.get(Role::Priority).and_then(|column| {
            if let Some(s) = item.status(Some(column)) {
                return Some(Tag {
                    label: s.label.clone(),
                    color: s.color.clone(),
                });
            }
            item.cell(column).map(|c| Tag {
                label: c.text.clone(),
                color: None,
            })
        });
        let people = item.people_in(roles.get(Role::People));
        let sprint = cell(Role::Sprint);
        Card {
            provider: item.provider,
            id: item.id.clone(),
            board_id: item.board_id.clone(),
            title: item.title.clone(),
            url: item.url.clone(),
            group: item.group.clone(),
            status,
            done,
            priority,
            people: people.map(|p| p.names.clone()).unwrap_or_default(),
            people_ids: people.map(|p| p.people.clone()).unwrap_or_default(),
            points: cell(Role::Points).and_then(|c| c.number()),
            start: cell(Role::Start).and_then(|c| c.date()),
            due: cell(Role::Due).and_then(|c| c.date()),
            kind: labels(Role::Type),
            epic: labels(Role::Epic),
            module: labels(Role::Module),
            sprint_ids: sprint.map(|c| c.ids.clone()).unwrap_or_default(),
            sprint_name: sprint.map(|c| c.text.clone()).filter(|t| !t.is_empty()),
            subitems: item.subitem_count(),
            updated_at: item.updated_at.clone(),
            number: item.issue_number(),
        }
    }

    /// Assigns `id` (shown as `name`), or unassigns them when assigned. A
    /// tracker with one assignee per item replaces whoever had it.
    pub fn toggle_person(&mut self, id: &str, name: &str) {
        if let Some(ix) = self.people_ids.iter().position(|p| p == id) {
            self.people_ids.remove(ix);
            self.people.retain(|n| n != name);
            return;
        }
        if self.provider.single_assignee() {
            self.people_ids.clear();
            self.people.clear();
        }
        self.people_ids.push(id.to_owned());
        self.people.push(name.to_owned());
    }

    /// Past its due date and not done.
    pub fn overdue(&self, today: NaiveDate) -> bool {
        !self.done && self.due.is_some_and(|due| due < today)
    }
}

/// Whether a status label means done: the labels monday flags done, plus
/// the binding's Done label; with neither, a label named done or completed.
pub fn is_done(label: &str, options: &[StatusOption], binding_done: Option<&str>) -> bool {
    let flagged = options.iter().any(|o| o.done);
    if flagged || binding_done.is_some() {
        return options
            .iter()
            .any(|o| o.done && o.label.eq_ignore_ascii_case(label))
            || binding_done.is_some_and(|d| d.eq_ignore_ascii_case(label));
    }
    matches!(
        words(label).join(" ").as_str(),
        "done" | "completed" | "complete" | "finished"
    )
}

/// Where a status label sits in a usual workflow, for boards whose label
/// order monday.com did not state: not started and backlog, to do, in
/// progress, review and test, stuck and blocked, done; unknown labels
/// between to do and in progress.
pub fn workflow_rank(label: &str, done: bool) -> u8 {
    if done {
        return 6;
    }
    let w = words(label);
    let has = |list: &[&str]| w.iter().any(|x| list.contains(&x.as_str()));
    let text = w.join(" ");
    if text.contains("not started") || has(&["backlog", "new", "icebox", "open", "idea", "ideas"]) {
        0
    } else if has(&[
        "stuck",
        "blocked",
        "blocker",
        "waiting",
        "hold",
        "paused",
        "impediment",
    ]) {
        5
    } else if has(&[
        "review",
        "test",
        "testing",
        "qa",
        "verify",
        "verification",
        "uat",
        "staging",
        "pr",
    ]) {
        4
    } else if text.contains("to do") || has(&["todo", "ready", "planned", "next", "selected"]) {
        1
    } else if text.contains("working on it")
        || has(&[
            "progress",
            "doing",
            "working",
            "development",
            "dev",
            "active",
            "started",
        ])
    {
        3
    } else if matches!(
        text.as_str(),
        "done" | "completed" | "complete" | "finished" | "closed" | "released" | "merged"
    ) {
        6
    } else {
        2
    }
}

/// One kanban column: a status label, or "No status".
#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    /// The label; `None` is the "No status" lane.
    pub label: Option<String>,
    pub color: Option<String>,
    pub done: bool,
    pub cards: Vec<Card>,
}

impl Lane {
    pub fn title(&self) -> &str {
        self.label.as_deref().unwrap_or("No status")
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub cards: usize,
    pub done: usize,
    pub points_total: f64,
    pub points_done: f64,
    /// See [`Sprint::days_left`].
    pub days_left: Option<i64>,
    /// 0.0–1.0: by points when cards have points, else by count.
    pub progress: f32,
}

/// A sprint's items as the Sprint board shows them.
#[derive(Clone, Debug, PartialEq)]
pub struct SprintBoard {
    pub sprint: Option<Sprint>,
    /// The board the cards are on (the sprint's board, or the Tasks board).
    pub board_id: String,
    pub roles: BoardRoles,
    /// The lanes' column; dragging a card between lanes sets it.
    pub status_column: Option<String>,
    /// The status labels in board order, then labels only cards use, then "No status".
    pub lanes: Vec<Lane>,
    pub summary: Summary,
    /// More items exist than were fetched.
    pub truncated: bool,
    pub fetched_at: u64,
}

impl SprintBoard {
    /// Lanes, cards and summary for `items` of the board `schema` describes.
    /// `done_label` is the binding's Done label ([`TrackerBinding::label_for`]).
    pub fn build(
        schema: &BoardSchema,
        roles: &BoardRoles,
        items: &[WorkItem],
        sprint: Option<Sprint>,
        done_label: Option<&str>,
        today: NaiveDate,
    ) -> Self {
        let status_column = roles.get(Role::Status).map(str::to_owned);
        let options = status_column
            .as_deref()
            .map(|c| schema.status_options(c))
            .unwrap_or_default();
        let mut lanes: Vec<Lane> = options
            .iter()
            .map(|o| Lane {
                label: Some(o.label.clone()),
                color: o.color.clone(),
                done: is_done(&o.label, options, done_label),
                cards: Vec::new(),
            })
            .collect();
        let mut none = Lane {
            label: None,
            color: None,
            done: false,
            cards: Vec::new(),
        };
        let mut summary = Summary::default();
        for item in items {
            let card = Card::from_item(item, schema, roles, done_label);
            summary.cards += 1;
            let points = card.points.unwrap_or(0.0);
            summary.points_total += points;
            if card.done {
                summary.done += 1;
                summary.points_done += points;
            }
            match &card.status {
                Some(status) => {
                    match lanes
                        .iter_mut()
                        .find(|l| l.label.as_deref() == Some(status.label.as_str()))
                    {
                        Some(lane) => lane.cards.push(card),
                        None => lanes.push(Lane {
                            label: Some(status.label.clone()),
                            color: status.color.clone(),
                            done: card.done,
                            cards: vec![card],
                        }),
                    }
                }
                None => none.cards.push(card),
            }
        }
        // monday's own order when it stated one, else a usual workflow.
        let stated = status_column
            .as_deref()
            .is_some_and(|c| schema.status_order.iter().any(|o| o == c));
        if !stated {
            lanes.sort_by_key(|l| workflow_rank(l.label.as_deref().unwrap_or(""), l.done));
        }
        lanes.push(none);
        summary.days_left = sprint.as_ref().and_then(|s| s.days_left(today));
        summary.progress = if summary.points_total > 0.0 {
            (summary.points_done / summary.points_total) as f32
        } else if summary.cards > 0 {
            summary.done as f32 / summary.cards as f32
        } else {
            0.0
        };
        SprintBoard {
            sprint,
            board_id: schema.id.clone(),
            roles: roles.clone(),
            status_column,
            lanes,
            summary,
            truncated: false,
            fetched_at: 0,
        }
    }

    pub fn card(&self, id: &str) -> Option<&Card> {
        self.lanes
            .iter()
            .flat_map(|l| &l.cards)
            .find(|c| c.id == id)
    }

    pub fn cards(&self) -> impl Iterator<Item = &Card> {
        self.lanes.iter().flat_map(|l| &l.cards)
    }
}

// ---------------------------------------------------------------------------
// Fetching, through the cache.

/// The boards the user can see; from the cache while it is fresh. A failed
/// request falls back to the last list.
pub fn board_list(
    client: &(impl Tracker + ?Sized),
    cache: &Cache,
    refresh: bool,
) -> Result<Vec<Container>, TrackerError> {
    let cached = cache.boards();
    let fresh = cache
        .boards_age_ms()
        .is_some_and(|age| age < BOARDS_FRESH_MS);
    if let (Some(boards), true, false) = (&cached, fresh, refresh) {
        return Ok(boards.clone());
    }
    match client.boards() {
        Ok(boards) => {
            let _ = cache.save_boards(&boards);
            Ok(boards)
        }
        Err(error) => cached.ok_or(error),
    }
}

/// A board's items; from the cache while fresh (see [`super::cache::FRESH_MS`]).
pub fn board_snapshot(
    client: &(impl Tracker + ?Sized),
    cache: &Cache,
    board: &str,
    refresh: bool,
) -> Result<BoardSnapshot, TrackerError> {
    let cached = cache.board(board);
    if let Some(snapshot) = cached
        .as_ref()
        .filter(|s| !refresh && s.is_fresh(crate::time::now_ms()))
    {
        return Ok(snapshot.clone());
    }
    match client.board(board) {
        Ok(mut snapshot) => {
            // The views travel with the schema. They seldom change: asked
            // once, then on an explicit refresh; a refusal keeps the last.
            let known = cached.and_then(|c| c.schema.views);
            snapshot.schema.views = match known {
                Some(views) if !refresh => Some(views),
                known => client.views(board).ok().or(known),
            };
            let _ = cache.save_board(&snapshot);
            Ok(snapshot)
        }
        Err(error) => cached.ok_or(error),
    }
}

/// A board's schema: the cached snapshot's, else one cheap request.
pub fn board_schema(
    client: &(impl Tracker + ?Sized),
    cache: &Cache,
    board: &str,
) -> Result<BoardSchema, TrackerError> {
    match cache.board(board) {
        Some(snapshot) => Ok(snapshot.schema),
        None => client.schema(board),
    }
}

/// The one "sprint" of a board without sprints: the board itself, running.
pub fn whole_board_sprint(schema: &BoardSchema) -> Sprint {
    Sprint {
        id: WHOLE_BOARD.into(),
        name: if schema.name.is_empty() {
            "Board".into()
        } else {
            schema.name.clone()
        },
        board_id: schema.id.clone(),
        number: None,
        start: None,
        end: None,
        state: SprintState::Active,
        goal: None,
    }
}

/// [`whole_board_sprint`]'s id.
pub const WHOLE_BOARD: &str = "whole-board";

/// Cards waiting for a sprint; `None` for a source without a backlog
/// (the whole board has none).
pub fn backlog(
    client: &(impl SprintTracker + ?Sized),
    cache: &Cache,
    source: &SprintSource,
    refresh: bool,
) -> Result<Option<BoardSnapshot>, TrackerError> {
    match source {
        SprintSource::WholeBoard { .. } => Ok(None),
        source => client.backlog_items(cache, source, refresh),
    }
}

/// Moves a card into `target` (`None`: the backlog); a board without
/// sprints has nowhere to move it.
pub fn move_card(
    client: &(impl SprintTracker + ?Sized),
    cache: &Cache,
    source: &SprintSource,
    item: &str,
    target: Option<&Sprint>,
) -> Result<(), TrackerError> {
    match source {
        SprintSource::WholeBoard { .. } => Err(TrackerError::Api(
            "This board has no sprints to move cards between.".into(),
        )),
        source => client.move_to_sprint(cache, source, item, target),
    }
}

/// Makes a card titled `title` in `sprint` and, with `status` (a status
/// column and label of `board`, the board the sprint's cards are on), sets
/// its status; answers the new card's id. The status is a second write, so
/// a card whose status was refused still exists, and the error says so.
pub fn create_card(
    client: &(impl SprintTracker + ?Sized),
    cache: &Cache,
    source: &SprintSource,
    sprint: Option<&Sprint>,
    title: &str,
    board: &str,
    status: Option<(&str, &str)>,
) -> Result<String, TrackerError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(TrackerError::Api("A card needs a title.".into()));
    }
    // A whole board's one "sprint" is no sprint of the tracker's.
    let sprint = sprint.filter(|s| s.id != WHOLE_BOARD);
    let id = client.create_card(cache, source, sprint, title)?;
    if let Some((column, label)) = status {
        client
            .set_status(board, &id, column, label)
            .map_err(|error| {
                TrackerError::Api(format!(
                    "The card was made, but not moved to {label}: {error}"
                ))
            })?;
    }
    Ok(id)
}

/// Sets `column` of `item` (on `board`) from `value` as text, by the
/// column's kind: a status label, a number, a day (`YYYY-MM-DD`), else the
/// tracker's plain-text form (a dropdown's label, text). Empty clears it
/// where the tracker can. People are set through
/// [`Tracker::set_people`].
pub fn set_field(
    client: &(impl Tracker + ?Sized),
    board: &str,
    item: &str,
    column: &super::Column,
    value: &str,
) -> Result<(), TrackerError> {
    let value = value.trim();
    match column.kind.as_str() {
        "status" if !value.is_empty() => client.set_status(board, item, &column.id, value),
        "numbers" => {
            let number = (!value.is_empty())
                .then(|| value.replace(',', ".").parse::<f64>())
                .transpose()
                .map_err(|_| TrackerError::Api(format!("\"{value}\" is no number.")))?;
            client.set_number(board, item, &column.id, number)
        }
        "date" => {
            let day = (!value.is_empty())
                .then(|| NaiveDate::parse_from_str(value, "%Y-%m-%d"))
                .transpose()
                .map_err(|_| TrackerError::Api(format!("\"{value}\" is no day (YYYY-MM-DD).")))?;
            client.set_date(board, item, &column.id, day)
        }
        "people" => Err(TrackerError::Api(
            "People are assigned, not typed: use the assignee change.".into(),
        )),
        _ => client.set_value(board, item, &column.id, value),
    }
}

/// What the Sprint board shows.
#[derive(Clone, Debug)]
pub struct SprintView {
    pub source: SprintSource,
    /// Every sprint, oldest first, for the sprint picker.
    pub sprints: Vec<Sprint>,
    pub board: SprintBoard,
}

/// Everything the Sprint board needs in one call: the source (binding or
/// detected), the sprints, and the chosen sprint's board (`sprint` by id,
/// else [`active_sprint`]). `Ok(None)` when no sprints were found.
pub fn load(
    client: &(impl SprintTracker + ?Sized),
    cache: &Cache,
    binding: &TrackerBinding,
    sprint: Option<&str>,
    refresh: bool,
    today: NaiveDate,
) -> Result<Option<SprintView>, TrackerError> {
    let Some(source) = client.sprint_source(cache, binding, today)? else {
        return Ok(None);
    };
    if let SprintSource::WholeBoard { board, .. } = &source {
        let snapshot = board_snapshot(client, cache, board, refresh)?;
        let whole = whole_board_sprint(&snapshot.schema);
        let roles = binding.roles_for(&snapshot.schema);
        let mut view = SprintBoard::build(
            &snapshot.schema,
            &roles,
            &snapshot.items,
            Some(whole.clone()),
            binding.label_for(StatusKey::Done),
            today,
        );
        view.truncated = snapshot.truncated;
        view.fetched_at = snapshot.fetched_at;
        return Ok(Some(SprintView {
            source,
            sprints: vec![whole],
            board: view,
        }));
    }
    let sprints = client.sprints(cache, binding, &source, refresh, today)?;
    let chosen = match sprint {
        Some(id) => sprints.iter().find(|s| s.id == id),
        None => active_sprint(&sprints, today),
    };
    let Some(chosen) = chosen.cloned() else {
        return Ok(None);
    };
    let snapshot = client.sprint_items(cache, &source, &chosen, refresh)?;
    let roles = binding.roles_for(&snapshot.schema);
    let mut board = SprintBoard::build(
        &snapshot.schema,
        &roles,
        &snapshot.items,
        Some(chosen),
        binding.label_for(StatusKey::Done),
        today,
    );
    board.truncated = snapshot.truncated;
    board.fetched_at = snapshot.fetched_at;
    Ok(Some(SprintView {
        source,
        sprints,
        board,
    }))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::integrations::{monday::sprint::per_board_sprints, Cell, Column, PeopleCell};

    pub(crate) fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    pub(crate) fn board(id: &str, name: &str, workspace: &str) -> Container {
        Container {
            id: id.into(),
            name: name.into(),
            workspace: Some(workspace.into()),
        }
    }

    pub(crate) fn schema(id: &str, name: &str, columns: &[(&str, &str, &str)]) -> BoardSchema {
        BoardSchema {
            id: id.into(),
            name: name.into(),
            columns: columns
                .iter()
                .map(|(id, title, kind)| Column {
                    id: (*id).into(),
                    title: (*title).into(),
                    kind: (*kind).into(),
                })
                .collect(),
            ..Default::default()
        }
    }

    pub(crate) fn status(label: &str) -> StatusOption {
        StatusOption {
            label: label.into(),
            color: Some("#fff".into()),
            done: false,
        }
    }

    pub(crate) fn item(id: &str, status: Option<&str>, cells: Vec<Cell>) -> WorkItem {
        WorkItem {
            provider: Provider::Monday,
            id: id.into(),
            board_id: "s15".into(),
            title: format!("Card {id}"),
            url: String::new(),
            group: None,
            statuses: status
                .map(|label| StatusCell {
                    column: "status".into(),
                    label: label.into(),
                    color: None,
                })
                .into_iter()
                .chain([StatusCell {
                    column: "priority".into(),
                    label: "High".into(),
                    color: Some("#007eb5".into()),
                }])
                .collect(),
            people: vec![PeopleCell {
                column: "assignee".into(),
                people: vec!["7".into()],
                names: vec!["Zoë".into()],
            }],
            updated_at: None,
            cells,
        }
    }

    pub(crate) fn cell(column: &str, kind: &str, text: &str) -> Cell {
        Cell {
            column: column.into(),
            kind: kind.into(),
            text: text.into(),
            ids: vec![],
        }
    }

    pub(crate) fn sprint_schema() -> BoardSchema {
        let mut schema = schema(
            "s15",
            "Sprint 15 (01/12 - 15/12)",
            &[
                ("status", "Status", "status"),
                ("assignee", "Assignee", "people"),
                ("priority", "Priority", "status"),
                ("due_date", "Due date", "date"),
                ("type", "Type", "dropdown"),
                ("sp", "Sprint Points", "numbers"),
                ("subtasks", "Subitems", "subtasks"),
            ],
        );
        schema.statuses = vec![(
            "status".into(),
            vec![
                status("Working on it"),
                status("Done"),
                status("Stuck"),
                status("test completed"),
            ],
        )];
        schema.status_order = vec!["status".into()];
        schema
    }

    #[test]
    fn lanes_without_a_stated_order_follow_a_usual_workflow() {
        let today = day(2026, 12, 5);
        let mut schema = sprint_schema();
        schema.status_order.clear();
        schema.statuses = vec![(
            "status".into(),
            [
                "Working on it",
                "Done",
                "Stuck",
                "Ready for review",
                "Not started",
                "To do",
                "Design",
            ]
            .into_iter()
            .map(status)
            .collect(),
        )];
        let roles = BoardRoles::detect(&schema);
        let board = SprintBoard::build(&schema, &roles, &[], None, None, today);
        let lanes: Vec<&str> = board.lanes.iter().map(|l| l.title()).collect();
        assert_eq!(
            lanes,
            [
                "Not started",
                "To do",
                "Design",
                "Working on it",
                "Ready for review",
                "Stuck",
                "Done",
                "No status"
            ]
        );
    }

    #[test]
    fn a_sprint_board_has_lanes_in_board_order_and_a_summary() {
        let today = day(2026, 12, 5);
        let schema = sprint_schema();
        let roles = BoardRoles::detect(&schema);
        let mut subtasks = cell("subtasks", "subtasks", "");
        subtasks.ids = vec!["91".into(), "92".into()];
        let items = vec![
            item(
                "1",
                Some("Working on it"),
                vec![
                    cell("sp", "numbers", "3"),
                    cell("due_date", "date", "2026-12-01"),
                    subtasks,
                ],
            ),
            item(
                "2",
                Some("Done"),
                vec![
                    cell("sp", "numbers", "5"),
                    cell("type", "dropdown", "Bug, UI"),
                ],
            ),
            item("3", None, vec![]),
            item("4", Some("Legacy"), vec![cell("sp", "numbers", "2")]),
        ];
        let sprints = per_board_sprints(
            &[board("s15", "Sprint 15 (01/12 - 15/12)", "P")],
            &[],
            None,
            today,
        );
        let board = SprintBoard::build(
            &schema,
            &roles,
            &items,
            sprints.first().cloned(),
            None,
            today,
        );
        let lanes: Vec<_> = board
            .lanes
            .iter()
            .map(|l| (l.title(), l.cards.len(), l.done))
            .collect();
        assert_eq!(
            lanes,
            [
                ("Working on it", 1, false),
                ("Done", 1, true),
                ("Stuck", 0, false),
                ("test completed", 0, false),
                ("Legacy", 1, false),
                ("No status", 1, false)
            ]
        );
        let one = board.card("1").unwrap();
        assert_eq!(one.points, Some(3.0));
        assert_eq!(one.subitems, 2);
        assert!(one.overdue(today));
        assert_eq!(one.priority.as_ref().unwrap().label, "High");
        assert_eq!(one.people, ["Zoë"]);
        assert_eq!(board.card("2").unwrap().kind, ["Bug", "UI"]);
        let s = &board.summary;
        assert_eq!(
            (s.cards, s.done, s.points_total, s.points_done),
            (4, 1, 10.0, 5.0)
        );
        assert_eq!(s.days_left, Some(11));
        assert!((s.progress - 0.5).abs() < 1e-6);
        // The binding's Done label decides when set.
        let board = SprintBoard::build(&schema, &roles, &items, None, Some("Legacy"), today);
        assert_eq!(board.summary.done, 1);
        assert!(board.card("4").unwrap().done);
        assert!(!board.card("2").unwrap().done);
    }

    #[test]
    fn done_labels_by_flag_binding_or_name() {
        let mut flagged = status("Shipped");
        flagged.done = true;
        assert!(is_done("Shipped", &[flagged.clone(), status("Done")], None));
        assert!(!is_done("Done", &[flagged, status("Done")], None));
        assert!(is_done("Done", &[status("Done")], None));
        assert!(is_done("completed", &[], None));
        assert!(!is_done("test completed", &[], None));
        assert!(is_done("Merged", &[], Some("merged")));
    }

    #[test]
    fn one_assignee_trackers_replace_the_assignee() {
        let schema = sprint_schema();
        let roles = BoardRoles::detect(&schema);
        let mut card = Card::from_item(&item("1", None, vec![]), &schema, &roles, None);
        card.toggle_person("8", "Grace");
        assert_eq!(card.people_ids, ["7", "8"], "monday keeps both");
        card.toggle_person("7", "Zoë");
        assert_eq!(card.people, ["Grace"]);
        card.provider = Provider::Linear;
        card.toggle_person("9", "Ada");
        assert_eq!(
            (card.people_ids.as_slice(), card.people.as_slice()),
            (&["9".to_owned()][..], &["Ada".to_owned()][..])
        );
    }

    #[test]
    fn cards_show_the_id_people_know() {
        let mut card = Card::made(
            Provider::Monday,
            "1234".into(),
            "b".into(),
            "x".into(),
            None,
        );
        assert_eq!(card.display_id(), "#1234");
        card.provider = Provider::Linear;
        card.id = "ENG-12".into();
        assert_eq!(card.display_id(), "ENG-12");
        card.provider = Provider::GitHub;
        card.id = "PVTI_lADO".into();
        assert_eq!(card.display_id(), "Draft");
        card.number = Some(12);
        assert_eq!(card.display_id(), "#12");
    }
}
