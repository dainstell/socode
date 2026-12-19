//! Work trackers (monday.com, Linear, GitHub Projects and Jira) behind one
//! model: accounts, boards, items and four statuses SOCode cares
//! about. The UI and agents talk to [`Tracker`], and the Sprint board to
//! [`sprint::SprintTracker`]; each provider maps its own shapes onto them.
//! A project works from one provider's board ([`ProjectIntegrations`]).
//!
//! Sign-in is a personal API token kept in the OS credential store (Jira's
//! site, email and token together), except GitHub, which signs in through
//! the GitHub CLI. There is no OAuth sign-in: monday's flow needs a client
//! secret at the token endpoint, which a desktop app cannot keep without a
//! broker.
pub mod branch;
pub mod cache;
pub mod config;
pub mod github;
pub mod jira;
pub mod linear;
pub mod monday;
pub mod roles;
pub mod sprint;
pub mod start;
pub mod views;
pub mod writeback;

use serde::{Deserialize, Serialize};
use std::fmt;

pub use cache::Cache;
pub use config::{ProjectIntegrations, TrackerBinding};
pub use roles::{BoardRoles, Role};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Provider {
    /// The first one SOCode supported, so the one a setting without a
    /// provider meant.
    #[default]
    Monday,
    Linear,
    /// GitHub Projects, through the GitHub CLI.
    #[serde(rename = "github")]
    GitHub,
    /// Jira Cloud's scrum boards.
    Jira,
}

impl Provider {
    pub const ALL: [Provider; 4] = [
        Provider::Monday,
        Provider::Linear,
        Provider::GitHub,
        Provider::Jira,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Provider::Monday => "monday",
            Provider::Linear => "linear",
            Provider::GitHub => "github",
            Provider::Jira => "jira",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Provider::Monday => "monday.com",
            Provider::Linear => "Linear",
            Provider::GitHub => "GitHub Projects",
            Provider::Jira => "Jira",
        }
    }

    /// Where a user makes the personal token this provider signs in with.
    pub fn token_help_url(self) -> &'static str {
        match self {
            Provider::Monday => "https://developer.monday.com/api-reference/docs/authentication",
            Provider::Linear => "https://linear.app/settings/account/security",
            Provider::GitHub => "https://cli.github.com/manual/gh_auth_refresh",
            Provider::Jira => "https://id.atlassian.com/manage-profile/security/api-tokens",
        }
    }

    /// What a branch for one of its items starts with
    /// ([`WorkItem::branch_name`]); none where the item's own id says it
    /// (`ENG-123`).
    pub fn branch_prefix(self) -> Option<&'static str> {
        match self {
            Provider::Monday => Some("mon"),
            Provider::Linear | Provider::GitHub | Provider::Jira => None,
        }
    }

    /// Whether an item has one assignee at most (Linear, Jira).
    pub fn single_assignee(self) -> bool {
        matches!(self, Provider::Linear | Provider::Jira)
    }

    /// Whether it signs in with a token SOCode keeps (GitHub signs in
    /// through the GitHub CLI).
    pub fn uses_token(self) -> bool {
        !matches!(self, Provider::GitHub)
    }

    /// Whether `id` can be one of its items' ids: monday's are numbers,
    /// Linear's identifiers (`ENG-123`).
    pub fn is_item_id(self, id: &str) -> bool {
        match self {
            Provider::Monday => !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()),
            Provider::Linear | Provider::Jira => is_identifier(id),
            // A merged pull request closes its issue on GitHub itself.
            Provider::GitHub => false,
        }
    }

    /// A board's address, from the account's `slug` (see [`Account::slug`]).
    pub fn board_url(self, slug: &str, board: &str) -> Option<String> {
        if slug.is_empty() {
            return None;
        }
        match self {
            Provider::Monday => Some(format!("https://{slug}.monday.com/boards/{board}")),
            // A team's address takes its key, not its id: boards carry it
            // (`BoardSchema::url`).
            Provider::Linear | Provider::GitHub | Provider::Jira => None,
        }
    }

    /// The data source password store's account of this provider's token.
    pub(crate) fn credential_id(self) -> String {
        format!("integration:{}", self.id())
    }
}

/// The statuses SOCode moves an item through. Each board maps them onto
/// its own labels ([`TrackerBinding::status_map`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StatusKey {
    Todo,
    InProgress,
    InReview,
    Done,
}

impl StatusKey {
    pub const ALL: [StatusKey; 4] = [
        StatusKey::Todo,
        StatusKey::InProgress,
        StatusKey::InReview,
        StatusKey::Done,
    ];

    pub fn label(self) -> &'static str {
        match self {
            StatusKey::Todo => "To do",
            StatusKey::InProgress => "In progress",
            StatusKey::InReview => "In review",
            StatusKey::Done => "Done",
        }
    }
}

/// The signed-in user.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub email: String,
    /// The monday.com account (the team's organisation) the user is in.
    #[serde(default)]
    pub team: String,
    /// The account's subdomain, `<slug>.monday.com`.
    #[serde(default)]
    pub slug: String,
}

/// A board (monday), project (Jira) or list (ClickUp).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Container {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub workspace: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Column {
    pub id: String,
    pub title: String,
    /// The provider's column type: `status`, `people`, `long_text`, ...
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusOption {
    pub label: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub done: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub color: Option<String>,
}

/// A board's columns, groups and the labels of each status column.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardSchema {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub columns: Vec<Column>,
    #[serde(default)]
    pub groups: Vec<Group>,
    /// Status column id → its labels, in the board's order.
    #[serde(default)]
    pub statuses: Vec<(String, Vec<StatusOption>)>,
    /// `board_relation` column id → the boards it links to (empty when the
    /// column's settings did not say).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<(String, Vec<String>)>,
    /// Status column id → its labels' ids (`compare_value` in view
    /// filters) and texts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub status_ids: Vec<(String, Vec<(String, String)>)>,
    /// Dropdown column id → its labels' ids (`compare_value` in view
    /// filters) and texts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropdown_ids: Vec<(String, Vec<(String, String)>)>,
    /// The status columns whose label order monday.com stated (typed
    /// `index`, or `labels_positions_v2`); the others are in id order, which
    /// means nothing to people.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub status_order: Vec<String>,
    /// The board's saved views; `None` when they were never asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub views: Option<Vec<views::BoardView>>,
}

impl BoardSchema {
    pub fn columns_of<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Column> + 'a {
        self.columns.iter().filter(move |c| c.kind == kind)
    }

    pub fn status_options(&self, column: &str) -> &[StatusOption] {
        self.statuses
            .iter()
            .find(|(id, _)| id == column)
            .map_or(&[], |(_, options)| options.as_slice())
    }

    /// The text of status label `id` (its monday id) in `column`.
    pub fn status_label(&self, column: &str, id: &str) -> Option<&str> {
        self.status_ids
            .iter()
            .find(|(c, _)| c == column)
            .and_then(|(_, labels)| labels.iter().find(|(i, _)| i == id))
            .map(|(_, label)| label.as_str())
    }

    /// The text of dropdown label `id` (its monday id) in `column`.
    pub fn dropdown_label(&self, column: &str, id: &str) -> Option<&str> {
        self.dropdown_ids
            .iter()
            .find(|(c, _)| c == column)
            .and_then(|(_, labels)| labels.iter().find(|(i, _)| i == id))
            .map(|(_, label)| label.as_str())
    }

    pub fn column(&self, id: &str) -> Option<&Column> {
        self.columns.iter().find(|c| c.id == id)
    }

    /// The boards a `board_relation` column links to.
    pub fn relation_boards(&self, column: &str) -> &[String] {
        self.relations
            .iter()
            .find(|(id, _)| id == column)
            .map_or(&[], |(_, boards)| boards.as_slice())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusCell {
    pub column: String,
    pub label: String,
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeopleCell {
    pub column: String,
    /// The user ids assigned; teams are left out.
    pub people: Vec<String>,
    /// The names shown in the cell, teams included.
    #[serde(default)]
    pub names: Vec<String>,
}

/// One item (monday), issue (Jira) or task (ClickUp).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkItem {
    pub provider: Provider,
    pub id: String,
    pub board_id: String,
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub group: Option<Group>,
    #[serde(default)]
    pub statuses: Vec<StatusCell>,
    #[serde(default)]
    pub people: Vec<PeopleCell>,
    #[serde(default)]
    pub updated_at: Option<String>,
    /// The other columns a card shows (numbers, dates, dropdowns, text,
    /// relations, subitems, ...). Missing in caches written before them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<Cell>,
}

/// One column value of an item other than status and people.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cell {
    pub column: String,
    /// The provider's column type: `numbers`, `date`, `dropdown`, `board_relation`, ...
    pub kind: String,
    /// The value as text: numbers plain (`5`, `2.5`), dates `YYYY-MM-DD`,
    /// timelines `YYYY-MM-DD - YYYY-MM-DD`, dropdowns `A, B`, checkboxes
    /// `true` or empty, relations the linked items' names.
    #[serde(default)]
    pub text: String,
    /// Linked item ids (`board_relation`) or subitem ids (`subtasks`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
}

impl Cell {
    pub fn number(&self) -> Option<f64> {
        self.text.trim().replace(',', ".").parse().ok()
    }

    /// The date (the start of a timeline).
    pub fn date(&self) -> Option<chrono::NaiveDate> {
        parse_day(&self.text)
    }

    /// A timeline's two ends, or a date's day twice.
    pub fn range(&self) -> Option<(chrono::NaiveDate, chrono::NaiveDate)> {
        let mut parts = self.text.split(" - ");
        let from = parse_day(parts.next()?)?;
        let to = parts.next().and_then(parse_day).unwrap_or(from);
        Some((from, to))
    }

    /// A dropdown's (or tags') labels.
    pub fn labels(&self) -> Vec<&str> {
        self.text
            .split(", ")
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect()
    }

    pub fn checked(&self) -> bool {
        matches!(self.text.trim(), "true" | "v" | "V")
    }
}

/// `YYYY-MM-DD` at the start of `text`.
pub(crate) fn parse_day(text: &str) -> Option<chrono::NaiveDate> {
    let text = text.trim();
    chrono::NaiveDate::parse_from_str(text.get(..10)?, "%Y-%m-%d").ok()
}

impl WorkItem {
    /// The label in `column`, or in the first status column when `None`.
    pub fn status(&self, column: Option<&str>) -> Option<&StatusCell> {
        match column {
            Some(column) => self.statuses.iter().find(|s| s.column == column),
            None => self.statuses.first(),
        }
    }

    /// The cell of `column`.
    pub fn cell(&self, column: &str) -> Option<&Cell> {
        self.cells.iter().find(|c| c.column == column)
    }

    /// How many subitems the item has.
    pub fn subitem_count(&self) -> usize {
        self.cells
            .iter()
            .filter(|c| c.kind == "subtasks")
            .map(|c| c.ids.len())
            .sum()
    }

    /// The people column `column` (the first when `None`).
    pub fn people_in(&self, column: Option<&str>) -> Option<&PeopleCell> {
        match column {
            Some(column) => self.people.iter().find(|p| p.column == column),
            None => self.people.first(),
        }
    }

    /// Whether `user` is among the people in `column` (any people column when `None`).
    pub fn assigned_to(&self, user: &str, column: Option<&str>) -> bool {
        self.people
            .iter()
            .filter(|cell| column.is_none_or(|c| cell.column == c))
            .any(|cell| cell.people.iter().any(|p| p == user))
    }

    /// A branch name for work on this item: `mon-1234-fix-login-redirect`.
    pub fn branch_name(&self) -> String {
        let mut slug = String::new();
        for ch in self.title.to_lowercase().chars() {
            if ch.is_ascii_alphanumeric() {
                slug.push(ch);
            } else if ch == '\u{307}' {
                // The dot `İ` keeps when lowercased.
            } else if let Some(ascii) = fold_to_ascii(ch) {
                slug.push(ascii);
            } else if !slug.ends_with('-') && !slug.is_empty() {
                slug.push('-');
            }
            if slug.len() >= 40 {
                break;
            }
        }
        let slug = slug.trim_matches('-');
        let id = match (self.provider, self.provider.branch_prefix()) {
            // GitHub's own form: the issue's number, `12-fix-login`.
            (Provider::GitHub, _) => match self.issue_number() {
                Some(number) => number.to_string(),
                None => "draft".into(),
            },
            (_, Some(prefix)) => format!("{prefix}-{}", self.id),
            (_, None) => self.id.to_ascii_lowercase(),
        };
        if slug.is_empty() {
            id
        } else {
            format!("{id}-{slug}")
        }
    }
}

/// A team-keyed identifier: `ENG-123` (a key of letters and digits that
/// starts with a letter, a dash, a number).
pub fn is_identifier(id: &str) -> bool {
    let Some((key, number)) = id.split_once('-') else {
        return false;
    };
    key.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && key.chars().all(|c| c.is_ascii_alphanumeric())
        && !number.is_empty()
        && number.chars().all(|c| c.is_ascii_digit())
}

/// The ASCII letter a dotted, cedilla or breve letter stands for.
pub(crate) fn fold_to_ascii(ch: char) -> Option<char> {
    Some(match ch {
        'ç' => 'c',
        'ğ' => 'g',
        'ı' => 'i',
        'ö' => 'o',
        'ş' => 's',
        'ü' => 'u',
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub author: String,
    pub body: String,
    #[serde(default)]
    pub created_at: Option<String>,
    /// The update's id, for replies; empty when the provider did not send it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// Replies, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<Comment>,
}

/// A subitem of an item.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubItem {
    pub id: String,
    pub title: String,
    /// Its first status column's label.
    #[serde(default)]
    pub status: Option<String>,
}

/// A file attached to an item (a file column or an update).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRef {
    pub name: String,
    #[serde(default)]
    pub url: String,
}

/// An item with what an agent needs to work on it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemDetail {
    pub item: WorkItem,
    /// The item's long-text columns, joined.
    #[serde(default)]
    pub description: String,
    /// The newest updates first.
    #[serde(default)]
    pub comments: Vec<Comment>,
    #[serde(default)]
    pub subitems: Vec<SubItem>,
    #[serde(default)]
    pub files: Vec<FileRef>,
}

impl ItemDetail {
    /// The item as context for an agent's first prompt.
    pub fn to_prompt(&self) -> String {
        let mut out = format!(
            "# {} ({} item {})\n{}\n",
            self.item.title,
            self.item.provider.label(),
            self.item.id,
            self.item.url
        );
        if let Some(status) = self.item.status(None) {
            out.push_str(&format!("Status: {}\n", status.label));
        }
        let people: Vec<&str> = (self.item.people.iter())
            .flat_map(|cell| cell.names.iter().map(String::as_str))
            .collect();
        if !people.is_empty() {
            out.push_str(&format!("People: {}\n", people.join(", ")));
        }
        self.push_sections(&mut out, 5);
        out
    }

    /// Description, subitems, recent updates (at most `updates`) and files.
    pub(crate) fn push_sections(&self, out: &mut String, updates: usize) {
        if !self.description.trim().is_empty() {
            out.push_str(&format!("\n## Description\n{}\n", self.description.trim()));
        }
        if !self.subitems.is_empty() {
            out.push_str("\n## Subitems\n");
            for sub in &self.subitems {
                match &sub.status {
                    Some(status) => out.push_str(&format!("- {} ({status})\n", sub.title)),
                    None => out.push_str(&format!("- {}\n", sub.title)),
                }
            }
        }
        if !self.comments.is_empty() && updates > 0 {
            out.push_str("\n## Recent updates\n");
            for comment in self.comments.iter().take(updates) {
                out.push_str(&format!("- {}: {}\n", comment.author, comment.body.trim()));
                for reply in &comment.replies {
                    out.push_str(&format!("  - {}: {}\n", reply.author, reply.body.trim()));
                }
            }
        }
        if !self.files.is_empty() {
            out.push_str("\n## Files\n");
            for file in &self.files {
                if file.url.is_empty() {
                    out.push_str(&format!("- {}\n", file.name));
                } else {
                    out.push_str(&format!("- [{}]({})\n", file.name, file.url));
                }
            }
        }
    }
}

/// A board's items as last fetched.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardSnapshot {
    pub schema: BoardSchema,
    pub items: Vec<WorkItem>,
    /// Unix milliseconds.
    pub fetched_at: u64,
    /// More items exist than were fetched.
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrackerError {
    /// No token is saved.
    NotConnected,
    /// The token was refused: revoked, regenerated or mistyped.
    Unauthorized,
    /// A budget ran out; try again after this many seconds.
    RateLimited {
        retry_in: u64,
    },
    /// The account's daily call limit is spent until midnight UTC.
    DailyLimit,
    Network(String),
    Api(String),
}

impl fmt::Display for TrackerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TrackerError::NotConnected => {
                write!(f, "Not connected. Add a token in Settings → Integrations.")
            }
            TrackerError::Unauthorized => write!(
                f,
                "The token was refused. Paste a new one in Settings → Integrations."
            ),
            TrackerError::RateLimited { retry_in } => {
                write!(f, "Too many requests. Try again in {retry_in}s.")
            }
            TrackerError::DailyLimit => write!(
                f,
                "The account's daily API limit is used up; it resets at midnight UTC."
            ),
            TrackerError::Network(e) => write!(f, "Could not reach the service: {e}"),
            TrackerError::Api(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for TrackerError {}

/// Sends one GraphQL request with a token: `(http status, json body)`.
/// Tests answer with a script instead of the network.
pub trait Transport: Send + Sync {
    fn post(
        &self,
        token: &str,
        body: &serde_json::Value,
    ) -> Result<(u16, serde_json::Value), String>;
}

/// A transport that never reaches the network: reads fall back to the
/// cache, writes fail.
pub(crate) struct Offline;

impl Transport for Offline {
    fn post(&self, _: &str, _: &serde_json::Value) -> Result<(u16, serde_json::Value), String> {
        Err("offline".into())
    }
}

/// What a provider cannot do, as an error.
pub fn unsupported(provider: Provider, what: &str) -> TrackerError {
    TrackerError::Api(format!("{} cannot {what}.", provider.label()))
}

/// What every provider offers. The writes past [`Tracker::set_status`]
/// have defaults that refuse, so a provider adds them as it learns them.
pub trait Tracker: Send + Sync {
    fn provider(&self) -> Provider;
    fn me(&self) -> Result<Account, TrackerError>;
    fn boards(&self) -> Result<Vec<Container>, TrackerError>;
    fn board(&self, id: &str) -> Result<BoardSnapshot, TrackerError>;
    fn item(&self, id: &str) -> Result<ItemDetail, TrackerError>;
    fn comment(&self, item: &str, body: &str) -> Result<(), TrackerError>;
    /// Sets `column` of `item` on `board` to the label `label`.
    fn set_status(
        &self,
        board: &str,
        item: &str,
        column: &str,
        label: &str,
    ) -> Result<(), TrackerError>;

    /// A board's columns and groups; the provider's cheaper call when it
    /// has one.
    fn schema(&self, board: &str) -> Result<BoardSchema, TrackerError> {
        self.board(board).map(|snapshot| snapshot.schema)
    }

    /// A board's saved views; none where the provider has no such thing.
    fn views(&self, _board: &str) -> Result<Vec<views::BoardView>, TrackerError> {
        Ok(Vec::new())
    }

    /// An item with its newest `updates` comments (and their replies).
    fn item_detail(&self, id: &str, _updates: usize) -> Result<ItemDetail, TrackerError> {
        self.item(id)
    }

    /// An item's newest `limit` comments with their replies.
    fn updates(&self, item: &str, limit: usize) -> Result<Vec<Comment>, TrackerError> {
        self.item_detail(item, limit).map(|detail| detail.comments)
    }

    /// Posts a comment on `item`, or a reply to the comment `parent`;
    /// answers its id (empty when the provider did not say).
    fn post_update(
        &self,
        item: &str,
        body: &str,
        parent: Option<&str>,
    ) -> Result<String, TrackerError> {
        match parent {
            None => self.comment(item, body).map(|()| String::new()),
            Some(_) => Err(unsupported(self.provider(), "reply to comments")),
        }
    }

    /// Sets a column from its plain text (a dropdown's label, ...); empty
    /// clears it.
    fn set_value(
        &self,
        _board: &str,
        _item: &str,
        _column: &str,
        _value: &str,
    ) -> Result<(), TrackerError> {
        Err(unsupported(self.provider(), "change this field"))
    }

    /// Replaces the people in a people column; empty clears it.
    fn set_people(
        &self,
        _board: &str,
        _item: &str,
        _column: &str,
        _users: &[String],
    ) -> Result<(), TrackerError> {
        Err(unsupported(self.provider(), "change assignees"))
    }

    /// Sets a number (story points); `None` clears it.
    fn set_number(
        &self,
        _board: &str,
        _item: &str,
        _column: &str,
        _value: Option<f64>,
    ) -> Result<(), TrackerError> {
        Err(unsupported(self.provider(), "change this number"))
    }

    /// Sets a date; `None` clears it.
    fn set_date(
        &self,
        _board: &str,
        _item: &str,
        _column: &str,
        _value: Option<chrono::NaiveDate>,
    ) -> Result<(), TrackerError> {
        Err(unsupported(self.provider(), "change dates"))
    }

    /// Renames an item.
    fn set_title(&self, _board: &str, _item: &str, _title: &str) -> Result<(), TrackerError> {
        Err(unsupported(self.provider(), "rename cards"))
    }

    /// Replaces an item's description (plain text or Markdown).
    fn set_description(&self, _board: &str, _item: &str, _text: &str) -> Result<(), TrackerError> {
        Err(unsupported(self.provider(), "change descriptions"))
    }

    /// Deletes an item (GitHub: takes it off the project; a draft goes).
    fn delete_item(&self, _board: &str, _item: &str) -> Result<(), TrackerError> {
        Err(unsupported(self.provider(), "delete cards"))
    }
}

/// The saved token. `Err` means the credential store could not be read.
pub fn token(provider: Provider) -> Result<Option<String>, String> {
    // One credential store item holds every SOCode secret, so macOS asks
    // for access once, not once per kind of secret.
    crate::db::source::saved_password_checked(&provider.credential_id())
}

pub fn save_token(provider: Provider, token: &str) -> Result<(), String> {
    crate::db::source::save_password(&provider.credential_id(), token.trim())
}

pub fn forget_token(provider: Provider) {
    crate::db::source::forget_password(&provider.credential_id());
}

/// A client for `provider` signed in with its saved token.
pub fn connect(provider: Provider) -> Result<Box<dyn Tracker>, TrackerError> {
    connect_sprints(provider).map(|client| client as Box<dyn Tracker>)
}

/// [`connect`] for the Sprint board.
pub fn connect_sprints(provider: Provider) -> Result<Box<dyn sprint::SprintTracker>, TrackerError> {
    connect_sprints_in(provider, None)
}

/// [`connect_sprints`] for `project`, whose own GitHub account signs in
/// to GitHub Projects (the CLI's active one without a project).
pub fn connect_sprints_in(
    provider: Provider,
    project: Option<&std::path::Path>,
) -> Result<Box<dyn sprint::SprintTracker>, TrackerError> {
    if !provider.uses_token() {
        return Ok(match provider {
            Provider::GitHub => Box::new(github::GitHubProjects::new(project)),
            _ => unreachable!("every other provider uses a token"),
        });
    }
    let token = token(provider)
        .map_err(TrackerError::Api)?
        .ok_or(TrackerError::NotConnected)?;
    Ok(match provider {
        Provider::Monday => Box::new(monday::Monday::new(token)),
        Provider::Linear => Box::new(linear::Linear::new(token)),
        Provider::GitHub => Box::new(github::GitHubProjects::new(project)),
        Provider::Jira => Box::new(jira::Jira::from_token(&token)?),
    })
}

/// A client for `provider` that never goes online: reads answer from the
/// cache, writes fail.
pub fn offline(provider: Provider) -> Box<dyn sprint::SprintTracker> {
    match provider {
        Provider::Monday => Box::new(monday::Monday::offline()),
        Provider::Linear => Box::new(linear::Linear::offline()),
        Provider::GitHub => Box::new(github::GitHubProjects::offline()),
        Provider::Jira => Box::new(jira::Jira::offline()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(title: &str) -> WorkItem {
        WorkItem {
            provider: Provider::Monday,
            id: "1234".into(),
            board_id: "9".into(),
            title: title.into(),
            url: String::new(),
            group: None,
            statuses: vec![],
            people: vec![],
            updated_at: None,
            cells: vec![],
        }
    }

    #[test]
    fn branch_names_are_short_ascii_slugs_with_the_item_id() {
        assert_eq!(
            item("Fix login redirect!").branch_name(),
            "mon-1234-fix-login-redirect"
        );
        assert_eq!(
            item("Fix ÇĞÖŞÜ ı İ crash").branch_name(),
            "mon-1234-fix-cgosu-i-i-crash"
        );
        assert_eq!(item("  ").branch_name(), "mon-1234");
        assert!(item(&"x".repeat(200)).branch_name().len() <= 50);
    }

    #[test]
    fn assignment_is_checked_in_the_chosen_people_column() {
        let mut it = item("a");
        it.people = vec![
            PeopleCell {
                column: "owner".into(),
                people: vec!["7".into()],
                names: vec![],
            },
            PeopleCell {
                column: "reviewer".into(),
                people: vec!["8".into()],
                names: vec![],
            },
        ];
        assert!(it.assigned_to("7", None));
        assert!(it.assigned_to("8", None));
        assert!(it.assigned_to("7", Some("owner")));
        assert!(!it.assigned_to("8", Some("owner")));
    }

    #[test]
    fn the_prompt_carries_title_link_description_and_recent_updates() {
        let mut it = item("Fix login");
        it.url = "https://x.monday.com/boards/9/pulses/1234".into();
        it.statuses = vec![StatusCell {
            column: "status".into(),
            label: "Working on it".into(),
            color: None,
        }];
        let detail = ItemDetail {
            item: it,
            description: "Users loop back to /login.".into(),
            comments: vec![Comment {
                author: "Zoë".into(),
                body: "Only on Safari".into(),
                created_at: None,
                id: String::new(),
                replies: vec![],
            }],
            subitems: vec![],
            files: vec![],
        };
        let prompt = detail.to_prompt();
        assert!(prompt.starts_with("# Fix login (monday.com item 1234)\nhttps://x.monday.com"));
        assert!(prompt.contains("Status: Working on it"));
        assert!(prompt.contains("Users loop back"));
        assert!(prompt.contains("- Zoë: Only on Safari"));
    }
}
