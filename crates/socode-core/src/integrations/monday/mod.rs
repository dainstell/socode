//! monday.com's GraphQL API (`api.monday.com/v2`), pinned to one version.
//!
//! [`Monday`] answers the provider-neutral [`Tracker`] and, in [`sprint`],
//! [`super::sprint::SprintTracker`]. Calls only monday has stay inherent
//! methods (other trackers have no groups, board relations or column JSON):
//! [`Monday::change_column_value`], [`Monday::set_relation`],
//! [`Monday::move_item_to_group`], [`Monday::move_item_to_board`] and
//! [`Monday::create_item`].
pub mod sprint;

use super::{
    Account, BoardSchema, BoardSnapshot, Cell, Column, Comment, Container, FileRef, Group,
    ItemDetail, PeopleCell, Provider, StatusCell, StatusOption, SubItem, Tracker, TrackerError,
    WorkItem,
};
use serde_json::{json, Value};
use std::time::Duration;

const ENDPOINT: &str = "https://api.monday.com/v2";
/// Pinned so a new monday release cannot change answers under us. Move it on
/// deliberately: versions are supported about a year (see api-versioning).
pub const API_VERSION: &str = "2026-10";
/// Items fetched per request, and in all, per board: enough for a sprint
/// board, few enough that a free plan's 200 daily calls last.
const PAGE: usize = 200;
const MAX_ITEMS: usize = 1000;

/// The most updates (with their replies) an item's detail asks for.
pub const MAX_UPDATES: usize = 40;
/// Long text kept on a board's items; the item's detail has all of it.
const SHORT_TEXT: usize = 300;

const ITEM_FIELDS: &str = "id name url updated_at board { id } group { id title color } \
     column_values { id type text \
       ... on StatusValue { label label_style { color } } \
       ... on PeopleValue { persons_and_teams { id kind } } \
       ... on BoardRelationValue { linked_item_ids display_value } \
       ... on SubtasksValue { subitems_ids } }";

/// [`ITEM_FIELDS`] without the fragments an older API version may refuse.
const BASIC_ITEM_FIELDS: &str = "id name url updated_at board { id } group { id title color } \
     column_values { id type text \
       ... on StatusValue { label label_style { color } } \
       ... on PeopleValue { persons_and_teams { id kind } } }";

/// The column types kept in [`WorkItem::cells`].
const CELL_KINDS: [&str; 10] = [
    "numbers",
    "date",
    "timeline",
    "dropdown",
    "text",
    "checkbox",
    "board_relation",
    "subtasks",
    "long_text",
    "tags",
];

/// An error that says the query asked for something this API version lacks.
fn unsupported(message: &str) -> bool {
    [
        "Cannot query field",
        "Unknown type",
        "Unknown argument",
        "Fragment cannot be spread",
    ]
    .iter()
    .any(|needle| message.contains(needle))
}

use super::Offline;
pub use super::Transport;

struct Http(ureq::Agent);

impl Transport for Http {
    fn post(&self, token: &str, body: &Value) -> Result<(u16, Value), String> {
        let response = match self
            .0
            .post(ENDPOINT)
            .set("Authorization", token)
            .set("API-Version", API_VERSION)
            .set("Content-Type", "application/json")
            .set("User-Agent", "SOCode")
            .send_string(&body.to_string())
        {
            Ok(response) | Err(ureq::Error::Status(_, response)) => response,
            Err(error) => return Err(error.to_string()),
        };
        let status = response.status();
        let value = response
            .into_string()
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null);
        Ok((status, value))
    }
}

pub struct Monday {
    token: String,
    transport: Box<dyn Transport>,
    /// The API refused [`ITEM_FIELDS`] once; later requests ask for the basic ones.
    basic: std::sync::atomic::AtomicBool,
}

impl Monday {
    pub fn new(token: String) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(60))
            .build();
        Self::with_transport(token, Box::new(Http(agent)))
    }

    pub fn with_transport(token: String, transport: Box<dyn Transport>) -> Self {
        Self {
            token,
            transport,
            basic: Default::default(),
        }
    }

    /// A client that never reaches monday.com: every read falls back to
    /// the cache, every write fails.
    pub fn offline() -> Self {
        Self::with_transport(String::new(), Box::new(Offline))
    }

    /// A client signed in with the saved token.
    pub fn connect() -> Result<Self, TrackerError> {
        let token = super::token(Provider::Monday)
            .map_err(TrackerError::Api)?
            .ok_or(TrackerError::NotConnected)?;
        Ok(Self::new(token))
    }

    fn query(&self, query: &str, variables: Value) -> Result<Value, TrackerError> {
        let body = json!({ "query": query, "variables": variables });
        let (status, value) = self
            .transport
            .post(&self.token, &body)
            .map_err(TrackerError::Network)?;
        if let Some(error) = error_of(status, &value) {
            return Err(error);
        }
        Ok(value.get("data").cloned().unwrap_or(Value::Null))
    }

    fn schema_and_first_page(
        &self,
        id: &str,
        settings: &str,
        fields: &str,
    ) -> Result<Value, TrackerError> {
        let query = format!(
            "query ($ids: [ID!], $limit: Int!) {{ boards(ids: $ids) {{ id name url \
               columns {{ id title type {settings} }} groups {{ id title color }} \
               items_page(limit: $limit) {{ cursor items {{ {fields} }} }} }} }}"
        );
        self.query(&query, json!({ "ids": [id], "limit": PAGE }))
    }

    fn item_fields(&self) -> &'static str {
        if self.basic.load(std::sync::atomic::Ordering::Relaxed) {
            BASIC_ITEM_FIELDS
        } else {
            ITEM_FIELDS
        }
    }

    fn mutate(&self, query: &str, variables: Value) -> Result<Value, TrackerError> {
        self.query(query, variables)
    }

    /// A board's columns and groups, without its items: one cheap request.
    pub fn schema(&self, board: &str) -> Result<BoardSchema, TrackerError> {
        let ask = |settings: &str| {
            self.query(
                &format!(
                    "query ($ids: [ID!]) {{ boards(ids: $ids) {{ id name url \
                       columns {{ id title type {settings} }} groups {{ id title color }} }} }}"
                ),
                json!({ "ids": [board] }),
            )
        };
        let data = match ask("settings") {
            Err(TrackerError::Api(message)) if message.contains("settings") => ask("settings_str")?,
            other => other?,
        };
        first_board(&data).map(parse_schema)
    }

    /// A board's saved views with their filters (`views::parse_views`).
    pub fn views(&self, board: &str) -> Result<Vec<super::views::BoardView>, TrackerError> {
        let ask = |fields: &str| {
            self.query(
                &format!(
                    "query ($ids: [ID!]) {{ boards(ids: $ids) {{ id views {{ {fields} }} }} }}"
                ),
                json!({ "ids": [board] }),
            )
        };
        // `filter` is the typed form; an API without it keeps the filter in
        // `settings_str` alone.
        let data = match ask("id name type filter settings_str") {
            Err(TrackerError::Api(message)) if message.contains("filter") => {
                ask("id name type settings_str")?
            }
            other => other?,
        };
        Ok(super::views::parse_views(first_board(&data)?))
    }

    /// Sets any column with monday's column JSON (`{"label": "Done"}`,
    /// `{"date": "2026-12-01"}`, ...), see monday's column-types reference.
    pub fn change_column_value(
        &self,
        board: &str,
        item: &str,
        column: &str,
        value: &Value,
    ) -> Result<(), TrackerError> {
        self.mutate(
            "mutation ($board: ID!, $item: ID!, $column: String!, $value: JSON!) { \
               change_column_value(board_id: $board, item_id: $item, column_id: $column, value: $value) { id } }",
            json!({ "board": board, "item": item, "column": column, "value": value.to_string() }),
        )
        .map(drop)
    }

    /// Sets a column from its plain text form; an empty `value` clears it.
    pub fn change_simple_value(
        &self,
        board: &str,
        item: &str,
        column: &str,
        value: &str,
    ) -> Result<(), TrackerError> {
        self.mutate(
            "mutation ($board: ID!, $item: ID!, $column: String!, $value: String) { \
               change_simple_column_value(board_id: $board, item_id: $item, column_id: $column, value: $value) { id } }",
            json!({ "board": board, "item": item, "column": column, "value": value }),
        )
        .map(drop)
    }

    /// Replaces the people in a people column; empty clears it.
    pub fn set_people(
        &self,
        board: &str,
        item: &str,
        column: &str,
        users: &[String],
    ) -> Result<(), TrackerError> {
        self.change_column_value(board, item, column, &people_value(users))
    }

    /// Sets a numbers column; `None` clears it.
    pub fn set_number(
        &self,
        board: &str,
        item: &str,
        column: &str,
        value: Option<f64>,
    ) -> Result<(), TrackerError> {
        let text = value.map(format_number).unwrap_or_default();
        self.change_simple_value(board, item, column, &text)
    }

    /// Sets a date column; `None` clears it.
    pub fn set_date(
        &self,
        board: &str,
        item: &str,
        column: &str,
        value: Option<chrono::NaiveDate>,
    ) -> Result<(), TrackerError> {
        let text = value
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        self.change_simple_value(board, item, column, &text)
    }

    /// Replaces the items a `board_relation` column links to (a task's sprint
    /// on monday dev boards); empty clears it.
    pub fn set_relation(
        &self,
        board: &str,
        item: &str,
        column: &str,
        items: &[String],
    ) -> Result<(), TrackerError> {
        self.change_column_value(board, item, column, &relation_value(items))
    }

    pub fn move_item_to_group(&self, item: &str, group: &str) -> Result<(), TrackerError> {
        self.mutate(
            "mutation ($item: ID!, $group: String!) { move_item_to_group(item_id: $item, group_id: $group) { id } }",
            json!({ "item": item, "group": group }),
        )
        .map(drop)
    }

    /// Moves an item to another board's group (a card into another sprint
    /// when each sprint is a board). Columns with the same id keep their values.
    pub fn move_item_to_board(
        &self,
        board: &str,
        group: &str,
        item: &str,
    ) -> Result<(), TrackerError> {
        self.mutate(
            "mutation ($board: ID!, $group: ID!, $item: ID!) { \
               move_item_to_board(board_id: $board, group_id: $group, item_id: $item) { id } }",
            json!({ "board": board, "group": group, "item": item }),
        )
        .map(drop)
    }

    /// Creates an item and answers its id. `column_values` is an object of
    /// column id → column JSON (`{}` for none); `group` `None` is the top group.
    pub fn create_item(
        &self,
        board: &str,
        group: Option<&str>,
        name: &str,
        column_values: &Value,
    ) -> Result<String, TrackerError> {
        let data = self.mutate(
            "mutation ($board: ID!, $group: String, $name: String!, $values: JSON) { \
               create_item(board_id: $board, group_id: $group, item_name: $name, column_values: $values) { id } }",
            json!({ "board": board, "group": group, "name": name, "values": column_values.to_string() }),
        )?;
        data.get("create_item")
            .and_then(|i| opt_text(i, "id"))
            .ok_or_else(|| TrackerError::Api("monday.com did not create the item".into()))
    }

    /// Posts an update on `item`, or a reply to the update `parent`; answers its id.
    pub fn post_update(
        &self,
        item: &str,
        body: &str,
        parent: Option<&str>,
    ) -> Result<String, TrackerError> {
        let data = match parent {
            Some(parent) => self.mutate(
                "mutation ($item: ID!, $parent: ID!, $body: String!) { \
                   create_update(item_id: $item, parent_id: $parent, body: $body) { id } }",
                json!({ "item": item, "parent": parent, "body": body }),
            )?,
            None => self.mutate(
                "mutation ($item: ID!, $body: String!) { create_update(item_id: $item, body: $body) { id } }",
                json!({ "item": item, "body": body }),
            )?,
        };
        Ok(data
            .get("create_update")
            .map(|u| text(u, "id"))
            .unwrap_or_default())
    }

    /// An item's newest `limit` updates (at most [`MAX_UPDATES`]) with replies.
    pub fn updates(&self, item: &str, limit: usize) -> Result<Vec<Comment>, TrackerError> {
        let data = self.query(
            &format!(
                "query ($ids: [ID!], $limit: Int!) {{ items(ids: $ids) {{ id updates(limit: $limit) {{ {UPDATE_FIELDS} }} }} }}"
            ),
            json!({ "ids": [item], "limit": limit.clamp(1, MAX_UPDATES) }),
        )?;
        Ok(data
            .get("items")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .map(|item| comments(item.get("updates")))
            .unwrap_or_default())
    }

    /// An item with its description, newest `updates` updates (with
    /// replies), subitems and files. [`Tracker::item`] asks for 10 updates.
    pub fn item_detail(&self, id: &str, updates: usize) -> Result<ItemDetail, TrackerError> {
        let rich = format!(
            "query ($ids: [ID!], $limit: Int!) {{ items(ids: $ids) {{ {ITEM_FIELDS} \
               long: column_values(types: [long_text]) {{ text }} \
               updates(limit: $limit) {{ {UPDATE_FIELDS} }} \
               subitems {{ id name column_values(types: [status]) {{ text }} }} \
               assets {{ id name url }} }} }}"
        );
        let basic = format!(
            "query ($ids: [ID!], $limit: Int!) {{ items(ids: $ids) {{ {BASIC_ITEM_FIELDS} \
               long: column_values(types: [long_text]) {{ text }} \
               updates(limit: $limit) {{ text_body created_at creator {{ name }} }} }} }}"
        );
        let variables = json!({ "ids": [id], "limit": updates.clamp(1, MAX_UPDATES) });
        let data = if self.basic.load(std::sync::atomic::Ordering::Relaxed) {
            self.query(&basic, variables)?
        } else {
            match self.query(&rich, variables.clone()) {
                Err(TrackerError::Api(message)) if unsupported(&message) => {
                    self.basic.store(true, std::sync::atomic::Ordering::Relaxed);
                    self.query(&basic, variables)?
                }
                other => other?,
            }
        };
        let value = data
            .get("items")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .ok_or_else(|| {
                TrackerError::Api("That item is gone, or you have no access to it.".into())
            })?;
        Ok(parse_detail(value))
    }
}

const UPDATE_FIELDS: &str = "id text_body created_at creator { name } \
     replies { id text_body created_at creator { name } }";

fn first_board(data: &Value) -> Result<&Value, TrackerError> {
    data.get("boards")
        .and_then(Value::as_array)
        .and_then(|b| b.first())
        .ok_or_else(|| TrackerError::Api("That board is gone, or you have no access to it.".into()))
}

/// A number as monday's numbers column takes it: `5`, `2.5`.
fn format_number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        value.to_string()
    }
}

/// An id as a JSON number when it is one (monday wants numbers in column JSON).
fn id_value(id: &str) -> Value {
    id.parse::<u64>().map_or_else(|_| json!(id), |n| json!(n))
}

/// The people column JSON for `users`.
pub fn people_value(users: &[String]) -> Value {
    json!({ "personsAndTeams": users.iter().map(|u| json!({ "id": id_value(u), "kind": "person" })).collect::<Vec<_>>() })
}

/// The `board_relation` column JSON linking `items`.
pub fn relation_value(items: &[String]) -> Value {
    json!({ "item_ids": items.iter().map(|i| id_value(i)).collect::<Vec<_>>() })
}

fn comment(update: &Value) -> Comment {
    Comment {
        author: update
            .get("creator")
            .map(|c| text(c, "name"))
            .unwrap_or_default(),
        body: text(update, "text_body"),
        created_at: opt_text(update, "created_at"),
        id: text(update, "id"),
        replies: update
            .get("replies")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(comment)
            .collect(),
    }
}

fn comments(updates: Option<&Value>) -> Vec<Comment> {
    updates
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(comment)
        .collect()
}

fn parse_detail(value: &Value) -> ItemDetail {
    let description = value
        .get("long")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|cell| text(cell, "text"))
        .filter(|t| !t.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    let subitems = value
        .get("subitems")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|sub| SubItem {
            id: text(sub, "id"),
            title: text(sub, "name"),
            status: sub
                .get("column_values")
                .and_then(Value::as_array)
                .and_then(|cells| cells.first())
                .and_then(|cell| opt_text(cell, "text")),
        })
        .collect();
    let files = value
        .get("assets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|asset| FileRef {
            name: text(asset, "name"),
            url: text(asset, "url"),
        })
        .filter(|f| !f.name.is_empty())
        .collect();
    let mut item = parse_item(value, "");
    // The detail carries the whole description; the item keeps the short form.
    item.cells.retain(|c| c.kind != "long_text");
    ItemDetail {
        item,
        description,
        comments: comments(value.get("updates")),
        subitems,
        files,
    }
}

/// The error a response carries, if any. monday answers errors in several
/// shapes: HTTP statuses, `errors[].extensions.code`, and a top-level `error_code`.
fn error_of(status: u16, value: &Value) -> Option<TrackerError> {
    let mut codes = Vec::new();
    let mut messages = Vec::new();
    let mut retry = value.get("retry_in_seconds").and_then(Value::as_u64);
    if let Some(code) = value.get("error_code").and_then(Value::as_str) {
        codes.push(code.to_owned());
    }
    for key in ["error_message", "errors"] {
        if let Some(text) = value.get(key).and_then(Value::as_str) {
            messages.push(text.to_owned());
        }
    }
    for error in value
        .get("errors")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(message) = error.get("message").and_then(Value::as_str) {
            messages.push(message.to_owned());
        }
        let extensions = error.get("extensions");
        if let Some(code) = extensions
            .and_then(|e| e.get("code"))
            .and_then(Value::as_str)
        {
            codes.push(code.to_owned());
        }
        retry = retry.or_else(|| {
            extensions
                .and_then(|e| e.get("retry_in_seconds"))
                .and_then(Value::as_u64)
        });
    }
    let has = |needle: &str| codes.iter().any(|c| c.eq_ignore_ascii_case(needle));
    if status == 401 || (status == 403 && has("UserUnauthorizedException")) || has("Unauthorized") {
        return Some(TrackerError::Unauthorized);
    }
    if has("DAILY_LIMIT_EXCEEDED") {
        return Some(TrackerError::DailyLimit);
    }
    let limited = [
        "COMPLEXITY_BUDGET_EXHAUSTED",
        "RATE_LIMIT_EXCEEDED",
        "IP_RATE_LIMIT_EXCEEDED",
        "ComplexityException",
        "maxConcurrencyExceeded",
    ];
    if status == 429 || limited.iter().any(|c| has(c)) {
        return Some(TrackerError::RateLimited {
            retry_in: retry.unwrap_or(30),
        });
    }
    if !messages.is_empty() || !codes.is_empty() {
        let text = if messages.is_empty() {
            codes.join(", ")
        } else {
            messages.join("; ")
        };
        return Some(TrackerError::Api(format!("monday.com: {text}")));
    }
    if status >= 400 {
        return Some(TrackerError::Api(format!(
            "monday.com answered HTTP {status}"
        )));
    }
    None
}

fn text(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn opt_text(value: &Value, key: &str) -> Option<String> {
    Some(text(value, key)).filter(|s| !s.is_empty())
}

fn group(value: &Value) -> Option<Group> {
    let id = opt_text(value, "id")?;
    Some(Group {
        id,
        title: text(value, "title"),
        color: opt_text(value, "color"),
    })
}

/// The strings in a JSON array of ids (numbers or strings).
fn ids(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| match v {
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .collect()
}

fn other_cell(column: String, kind: &str, value: &Value) -> Option<Cell> {
    let mut text = text(value, "text");
    let mut linked = Vec::new();
    match kind {
        "board_relation" => {
            linked = ids(value.get("linked_item_ids"));
            if let Some(shown) = opt_text(value, "display_value") {
                text = shown;
            }
        }
        "subtasks" => {
            linked = ids(value.get("subitems_ids"));
            text = String::new();
        }
        "checkbox" => {
            let checked = match value.get("checked") {
                Some(Value::Bool(b)) => *b,
                _ => matches!(text.trim(), "v" | "V" | "true"),
            };
            text = if checked {
                "true".into()
            } else {
                String::new()
            };
        }
        "long_text" if text.chars().count() > SHORT_TEXT => {
            text = text.chars().take(SHORT_TEXT).collect::<String>() + "…";
        }
        _ => {}
    }
    let text = text.trim().to_owned();
    (!text.is_empty() || !linked.is_empty()).then_some(Cell {
        column,
        kind: kind.to_owned(),
        text,
        ids: linked,
    })
}

fn parse_item(value: &Value, board: &str) -> WorkItem {
    let mut statuses = Vec::new();
    let mut people = Vec::new();
    let mut cells = Vec::new();
    for cell in value
        .get("column_values")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let cell_value = cell;
        let column = text(cell_value, "id");
        match cell.get("type").and_then(Value::as_str) {
            Some("status") => {
                let label = opt_text(cell, "label").or_else(|| opt_text(cell, "text"));
                if let Some(label) = label {
                    let color = cell.get("label_style").and_then(|s| opt_text(s, "color"));
                    statuses.push(StatusCell {
                        column,
                        label,
                        color,
                    });
                }
            }
            Some("people") => {
                let ids = cell
                    .get("persons_and_teams")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter(|p| p.get("kind").and_then(Value::as_str) != Some("team"))
                    .map(|p| text(p, "id"))
                    .filter(|id| !id.is_empty())
                    .collect();
                let names = text(cell, "text")
                    .split(", ")
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .map(str::to_owned)
                    .collect();
                people.push(PeopleCell {
                    column,
                    people: ids,
                    names,
                });
            }
            Some(kind) if CELL_KINDS.contains(&kind) => {
                cells.extend(other_cell(column, kind, cell_value));
            }
            _ => {}
        }
    }
    let board_id = value
        .get("board")
        .and_then(|b| opt_text(b, "id"))
        .unwrap_or_else(|| board.to_owned());
    WorkItem {
        provider: Provider::Monday,
        id: text(value, "id"),
        board_id,
        title: text(value, "name"),
        url: text(value, "url"),
        group: value.get("group").and_then(group),
        statuses,
        people,
        updated_at: opt_text(value, "updated_at"),
        cells,
    }
}

/// A status column's labels from its settings, in the board's order: the
/// typed `settings` (`{"labels": [{id, label, color, is_done, index}]}`,
/// `index` being the position) or the older `settings_str` (`{"labels":
/// {"1": "Done"}, "labels_colors": {"1": {"color": ..}}, "done_colors": [1],
/// "labels_positions_v2": {"1": 0}}`).
#[cfg(test)]
fn status_options(column: &Value) -> Vec<StatusOption> {
    status_labels(column).options
}

/// A status column's labels with their monday ids, and whether monday.com
/// stated their order (else they are in id order).
struct StatusLabels {
    options: Vec<StatusOption>,
    ids: Vec<(String, String)>,
    ordered: bool,
}

fn status_labels(column: &Value) -> StatusLabels {
    let settings = match column
        .get("settings")
        .or_else(|| column.get("settings_str"))
    {
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::Null),
        Some(other) => other.clone(),
        None => Value::Null,
    };
    // (position, id, option)
    let mut labels: Vec<(i64, String, StatusOption)> = Vec::new();
    let mut ordered = false;
    match settings.get("labels") {
        Some(Value::Array(list)) => {
            ordered = list.iter().any(|l| l.get("index").is_some());
            labels = list
                .iter()
                .filter(|l| l.get("is_deactivated").and_then(Value::as_bool) != Some(true))
                .filter_map(|l| {
                    let label = opt_text(l, "label")?;
                    let order = l.get("index").and_then(Value::as_i64).unwrap_or(i64::MAX);
                    Some((
                        order,
                        text(l, "id"),
                        StatusOption {
                            label,
                            color: opt_text(l, "hex").or_else(|| opt_text(l, "color")),
                            done: l.get("is_done").and_then(Value::as_bool).unwrap_or(false),
                        },
                    ))
                })
                .collect();
        }
        Some(Value::Object(map)) => {
            let done: Vec<String> = settings
                .get("done_colors")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|v| v.to_string())
                .collect();
            let positions = settings
                .get("labels_positions_v2")
                .and_then(Value::as_object);
            ordered = positions.is_some_and(|p| !p.is_empty());
            labels = map
                .iter()
                .filter_map(|(index, label)| {
                    let label = label.as_str().filter(|l| !l.is_empty())?;
                    let color = settings
                        .get("labels_colors")
                        .and_then(|c| c.get(index))
                        .and_then(|c| opt_text(c, "color"));
                    let id_order = index.parse().unwrap_or(i64::MAX);
                    let order = positions
                        .and_then(|p| p.get(index))
                        .and_then(Value::as_i64)
                        .unwrap_or(id_order);
                    Some((
                        order,
                        index.clone(),
                        StatusOption {
                            label: label.to_owned(),
                            color,
                            done: done.contains(index),
                        },
                    ))
                })
                .collect();
        }
        _ => {}
    }
    labels.sort_by_key(|(order, _, _)| *order);
    StatusLabels {
        ids: labels
            .iter()
            .filter(|(_, id, _)| !id.is_empty())
            .map(|(_, id, o)| (id.clone(), o.label.clone()))
            .collect(),
        options: labels.into_iter().map(|(_, _, o)| o).collect(),
        ordered,
    }
}

/// A dropdown column's labels with their monday ids, from the typed
/// `settings` (`{"labels": [{id, label, is_deactivated}]}`) or the older
/// `settings_str` (`{"labels": [{id, name}]}`).
fn dropdown_labels(column: &Value) -> Vec<(String, String)> {
    let settings = match column
        .get("settings")
        .or_else(|| column.get("settings_str"))
    {
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::Null),
        Some(other) => other.clone(),
        None => Value::Null,
    };
    settings
        .get("labels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|l| {
            let id = text(l, "id");
            let label = opt_text(l, "label").or_else(|| opt_text(l, "name"))?;
            (!id.is_empty()).then_some((id, label))
        })
        .collect()
}

/// The boards a `board_relation` column links to, from its settings
/// (`boardIds` in both the typed and the string form).
fn relation_boards(column: &Value) -> Vec<String> {
    let settings = match column
        .get("settings")
        .or_else(|| column.get("settings_str"))
    {
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::Null),
        Some(other) => other.clone(),
        None => Value::Null,
    };
    let mut boards = ids(settings.get("boardIds"));
    if boards.is_empty() {
        boards = ids(settings.get("board_ids"));
    }
    boards
}

fn parse_schema(board: &Value) -> BoardSchema {
    let mut schema = BoardSchema {
        id: text(board, "id"),
        name: text(board, "name"),
        url: opt_text(board, "url"),
        ..Default::default()
    };
    for column in board
        .get("columns")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let kind = text(column, "type");
        let id = text(column, "id");
        if kind == "status" {
            let labels = status_labels(column);
            schema.statuses.push((id.clone(), labels.options));
            if !labels.ids.is_empty() {
                schema.status_ids.push((id.clone(), labels.ids));
            }
            if labels.ordered {
                schema.status_order.push(id.clone());
            }
        }
        if kind == "dropdown" {
            let labels = dropdown_labels(column);
            if !labels.is_empty() {
                schema.dropdown_ids.push((id.clone(), labels));
            }
        }
        if kind == "board_relation" {
            schema.relations.push((id.clone(), relation_boards(column)));
        }
        schema.columns.push(Column {
            id,
            title: text(column, "title"),
            kind,
        });
    }
    schema.groups = board
        .get("groups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(group)
        .collect();
    schema
}

fn items_and_cursor(page: &Value, board: &str) -> (Vec<WorkItem>, Option<String>) {
    let items = page
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|item| parse_item(item, board))
        .collect();
    (items, opt_text(page, "cursor"))
}

impl Tracker for Monday {
    fn provider(&self) -> Provider {
        Provider::Monday
    }

    fn schema(&self, board: &str) -> Result<BoardSchema, TrackerError> {
        Monday::schema(self, board)
    }

    fn views(&self, board: &str) -> Result<Vec<super::views::BoardView>, TrackerError> {
        Monday::views(self, board)
    }

    fn item_detail(&self, id: &str, updates: usize) -> Result<ItemDetail, TrackerError> {
        Monday::item_detail(self, id, updates)
    }

    fn updates(&self, item: &str, limit: usize) -> Result<Vec<Comment>, TrackerError> {
        Monday::updates(self, item, limit)
    }

    fn post_update(
        &self,
        item: &str,
        body: &str,
        parent: Option<&str>,
    ) -> Result<String, TrackerError> {
        Monday::post_update(self, item, body, parent)
    }

    fn set_value(
        &self,
        board: &str,
        item: &str,
        column: &str,
        value: &str,
    ) -> Result<(), TrackerError> {
        self.change_simple_value(board, item, column, value)
    }

    fn set_people(
        &self,
        board: &str,
        item: &str,
        column: &str,
        users: &[String],
    ) -> Result<(), TrackerError> {
        Monday::set_people(self, board, item, column, users)
    }

    fn set_number(
        &self,
        board: &str,
        item: &str,
        column: &str,
        value: Option<f64>,
    ) -> Result<(), TrackerError> {
        Monday::set_number(self, board, item, column, value)
    }

    fn set_date(
        &self,
        board: &str,
        item: &str,
        column: &str,
        value: Option<chrono::NaiveDate>,
    ) -> Result<(), TrackerError> {
        Monday::set_date(self, board, item, column, value)
    }

    fn set_title(&self, board: &str, item: &str, title: &str) -> Result<(), TrackerError> {
        self.change_simple_value(board, item, "name", title)
    }

    fn delete_item(&self, _board: &str, item: &str) -> Result<(), TrackerError> {
        self.query(
            "mutation ($item: ID!) { delete_item(item_id: $item) { id } }",
            json!({ "item": item }),
        )
        .map(drop)
    }

    fn me(&self) -> Result<Account, TrackerError> {
        let data = self.query(
            "query { me { id name email account { id name slug } } }",
            json!({}),
        )?;
        let me = data
            .get("me")
            .ok_or_else(|| TrackerError::Api("monday.com sent no user".into()))?;
        let account = me.get("account").cloned().unwrap_or(Value::Null);
        Ok(Account {
            id: text(me, "id"),
            name: text(me, "name"),
            email: text(me, "email"),
            team: text(&account, "name"),
            slug: text(&account, "slug"),
        })
    }

    fn boards(&self) -> Result<Vec<Container>, TrackerError> {
        let mut boards = Vec::new();
        // Most recently used first; ten pages is a thousand boards.
        for page in 1..=10 {
            let data = self.query(
                "query ($page: Int!) { boards(limit: 100, page: $page, state: active, order_by: used_at) \
                   { id name type workspace { name } } }",
                json!({ "page": page }),
            )?;
            let list = data
                .get("boards")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let count = list.len();
            boards.extend(
                list.iter()
                    // Subitem boards and docs are not boards anyone picks.
                    .filter(|b| {
                        matches!(b.get("type").and_then(Value::as_str), None | Some("board"))
                    })
                    .map(|b| Container {
                        id: text(b, "id"),
                        name: text(b, "name"),
                        workspace: b.get("workspace").and_then(|w| opt_text(w, "name")),
                    }),
            );
            if count < 100 {
                break;
            }
        }
        Ok(boards)
    }

    fn board(&self, id: &str) -> Result<BoardSnapshot, TrackerError> {
        // `settings_str` gave way to the typed `settings` in 2025-10; an
        // account still answering the old shape gets the old field.
        // The richer item fields fall back the same way.
        let (mut settings, mut fields) = ("settings", self.item_fields());
        let data = loop {
            match self.schema_and_first_page(id, settings, fields) {
                Err(TrackerError::Api(message))
                    if settings == "settings" && message.contains("settings") =>
                {
                    settings = "settings_str";
                }
                Err(TrackerError::Api(message))
                    if fields == ITEM_FIELDS && unsupported(&message) =>
                {
                    fields = BASIC_ITEM_FIELDS;
                    self.basic.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                other => break other?,
            }
        };
        let board = first_board(&data)?;
        let schema = parse_schema(board);
        let (mut items, mut cursor) = board
            .get("items_page")
            .map(|page| items_and_cursor(page, id))
            .unwrap_or_default();
        while let Some(next) = cursor.take() {
            if items.len() >= MAX_ITEMS {
                cursor = Some(next);
                break;
            }
            let data = self.query(
                &format!(
                    "query ($cursor: String!, $limit: Int!) {{ next_items_page(cursor: $cursor, limit: $limit) \
                       {{ cursor items {{ {fields} }} }} }}"
                ),
                json!({ "cursor": next, "limit": PAGE }),
            )?;
            let (more, after) = data
                .get("next_items_page")
                .map(|page| items_and_cursor(page, id))
                .unwrap_or_default();
            items.extend(more);
            cursor = after;
        }
        Ok(BoardSnapshot {
            schema,
            items,
            fetched_at: crate::time::now_ms(),
            truncated: cursor.is_some(),
        })
    }

    fn item(&self, id: &str) -> Result<ItemDetail, TrackerError> {
        self.item_detail(id, 10)
    }

    fn comment(&self, item: &str, body: &str) -> Result<(), TrackerError> {
        self.query(
            "mutation ($item: ID!, $body: String!) { create_update(item_id: $item, body: $body) { id } }",
            json!({ "item": item, "body": body }),
        )
        .map(drop)
    }

    fn set_status(
        &self,
        board: &str,
        item: &str,
        column: &str,
        label: &str,
    ) -> Result<(), TrackerError> {
        self.query(
            "mutation ($board: ID!, $item: ID!, $column: String!, $value: String) { \
               change_simple_column_value(board_id: $board, item_id: $item, column_id: $column, value: $value) { id } }",
            json!({ "board": board, "item": item, "column": column, "value": label }),
        )
        .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// Answers requests in turn and keeps what was sent.
    #[derive(Clone, Default)]
    struct Script {
        answers: Arc<Mutex<Vec<(u16, Value)>>>,
        sent: Arc<Mutex<Vec<Value>>>,
    }

    impl Transport for Script {
        fn post(&self, token: &str, body: &Value) -> Result<(u16, Value), String> {
            assert_eq!(token, "tok");
            self.sent.lock().unwrap().push(body.clone());
            let mut answers = self.answers.lock().unwrap();
            Ok(if answers.is_empty() {
                (500, Value::Null)
            } else {
                answers.remove(0)
            })
        }
    }

    fn client(answers: Vec<(u16, Value)>) -> (Monday, Script) {
        let script = Script {
            answers: Arc::new(Mutex::new(answers)),
            ..Default::default()
        };
        (
            Monday::with_transport("tok".into(), Box::new(script.clone())),
            script,
        )
    }

    fn item_json(id: &str, status: &str, person: &str) -> Value {
        json!({
            "id": id, "name": format!("Item {id}"), "url": format!("https://t.monday.com/boards/9/pulses/{id}"),
            "board": { "id": "9" },
            "group": { "id": "topics", "title": "Sprint 4", "color": "#579bfc" },
            "column_values": [
                { "id": "status", "type": "status", "text": status, "label": status, "label_style": { "color": "#00c875" } },
                { "id": "person", "type": "people", "text": "Zoë",
                  "persons_and_teams": [ { "id": person, "kind": "person" }, { "id": "55", "kind": "team" } ] },
                { "id": "text", "type": "text", "text": "x" }
            ]
        })
    }

    #[test]
    fn me_reads_the_user_and_their_team() {
        let (monday, _) = client(vec![(
            200,
            json!({ "data": { "me": {
            "id": 7, "name": "Zoë", "email": "a@x.com", "account": { "id": 1, "name": "Acme", "slug": "acme" } } } }),
        )]);
        let me = monday.me().unwrap();
        assert_eq!(
            (me.id.as_str(), me.team.as_str(), me.slug.as_str()),
            ("7", "Acme", "acme")
        );
    }

    #[test]
    fn a_board_reads_its_schema_and_follows_the_cursor() {
        let first = json!({ "data": { "boards": [ {
            "id": "9", "name": "Sprint", "url": "https://t.monday.com/boards/9",
            "columns": [
                { "id": "status", "title": "Status", "type": "status", "settings": { "labels": [
                    { "id": 1, "label": "Done", "color": "green", "index": 2, "is_done": true },
                    { "id": 0, "label": "Working on it", "color": "orange", "index": 0 },
                    { "id": 5, "label": "Old", "index": 1, "is_deactivated": true } ] } },
                { "id": "person", "title": "Owner", "type": "people", "settings": {} }
            ],
            "groups": [ { "id": "topics", "title": "Sprint 4", "color": "#579bfc" } ],
            "items_page": { "cursor": "c1", "items": [ item_json("1", "Working on it", "7") ] }
        } ] } });
        let second = json!({ "data": { "next_items_page": { "cursor": null, "items": [ item_json("2", "Done", "8") ] } } });
        let (monday, script) = client(vec![(200, first), (200, second)]);
        let snapshot = monday.board("9").unwrap();
        assert_eq!(snapshot.schema.name, "Sprint");
        let labels: Vec<_> = snapshot
            .schema
            .status_options("status")
            .iter()
            .map(|o| o.label.as_str())
            .collect();
        assert_eq!(labels, ["Working on it", "Done"]);
        assert!(snapshot.schema.status_options("status")[1].done);
        assert_eq!(snapshot.items.len(), 2);
        assert!(!snapshot.truncated);
        let one = &snapshot.items[0];
        assert_eq!(one.status(Some("status")).unwrap().label, "Working on it");
        assert!(one.assigned_to("7", Some("person")));
        assert!(!one.assigned_to("55", None), "teams are not people");
        assert_eq!(one.group.as_ref().unwrap().title, "Sprint 4");
        let sent = script.sent.lock().unwrap();
        assert_eq!(sent[1]["variables"]["cursor"], "c1");
    }

    #[test]
    fn the_old_settings_string_is_read_too() {
        let column = json!({ "type": "status", "settings_str":
            "{\"labels\":{\"1\":\"Done\",\"0\":\"Working on it\",\"5\":\"\"},\"labels_colors\":{\"1\":{\"color\":\"#00c875\"}},\"done_colors\":[1]}" });
        let options = status_options(&column);
        assert_eq!(options.len(), 2);
        assert_eq!(options[0].label, "Working on it");
        assert_eq!((options[1].label.as_str(), options[1].done), ("Done", true));
        assert_eq!(options[1].color.as_deref(), Some("#00c875"));
        // Without positions the order is the ids', which monday does not show.
        assert!(!status_labels(&column).ordered);
    }

    #[test]
    fn dropdown_labels_keep_their_ids_in_both_settings_forms() {
        let typed = json!({ "id": "team", "type": "dropdown", "settings": {
            "labels": [ { "id": 1, "label": "Genesis" }, { "id": 2, "label": "Sentinel" } ] } });
        let legacy = json!({ "id": "team", "type": "dropdown",
            "settings_str": "{\"labels\":[{\"id\":1,\"name\":\"Genesis\"}]}" });
        let want = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(i, l)| (i.to_string(), l.to_string()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            dropdown_labels(&typed),
            want(&[("1", "Genesis"), ("2", "Sentinel")])
        );
        assert_eq!(dropdown_labels(&legacy), want(&[("1", "Genesis")]));
        let schema = parse_schema(&json!({ "id": "9", "name": "B", "columns": [typed] }));
        assert_eq!(schema.dropdown_label("team", "2"), Some("Sentinel"));
    }

    #[test]
    fn status_labels_follow_the_boards_positions_and_keep_their_ids() {
        let old = json!({ "type": "status", "settings_str":
            "{\"labels\":{\"0\":\"Working on it\",\"1\":\"Done\",\"2\":\"Stuck\",\"3\":\"Not started\"},\
              \"labels_positions_v2\":{\"0\":1,\"1\":3,\"2\":2,\"3\":0}}" });
        let labels = status_labels(&old);
        assert!(labels.ordered);
        let order: Vec<&str> = labels.options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(order, ["Not started", "Working on it", "Stuck", "Done"]);
        assert_eq!(labels.ids[0], ("3".to_owned(), "Not started".to_owned()));

        let typed = json!({ "id": "status", "type": "status", "title": "Status", "settings": { "labels": [
            { "id": 1, "label": "Done", "color": "done_green", "index": 2, "is_done": true },
            { "id": 0, "label": "Working on it", "color": "working_orange", "index": 1 },
            { "id": 11, "label": "Backlog", "color": "grey", "index": 0 },
            { "id": 7, "label": "Old", "index": 3, "is_deactivated": true } ] } });
        let schema = parse_schema(&json!({ "id": "9", "name": "B", "columns": [typed] }));
        let order: Vec<&str> = (schema.status_options("status").iter())
            .map(|o| o.label.as_str())
            .collect();
        assert_eq!(order, ["Backlog", "Working on it", "Done"]);
        assert_eq!(schema.status_order, ["status"]);
        assert_eq!(schema.status_label("status", "11"), Some("Backlog"));
        assert_eq!(schema.status_label("status", "7"), None, "deactivated");
    }

    #[test]
    fn views_are_asked_with_their_filter_and_without_it_on_refusal() {
        let refused = json!({ "errors": [ { "message": "Cannot query field \"filter\" on type \"BoardView\"." } ] });
        let ok = json!({ "data": { "boards": [ { "id": "9", "views": [
            { "id": "1", "name": "Mine", "type": "TableBoardView",
              "settings_str": "{\"filter\":{\"rules\":[{\"column_id\":\"person\",\"compare_value\":[\"assigned_to_me\"],\"operator\":\"any_of\"}]}}" },
            { "id": "2", "name": "Form", "type": "FormBoardView", "settings_str": "{}" } ] } ] } });
        let (monday, script) = client(vec![(200, refused), (200, ok)]);
        let views = monday.views("9").unwrap();
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].filter.rules[0].values, ["assigned_to_me"]);
        let sent = script.sent.lock().unwrap();
        assert!(sent[0]["query"].as_str().unwrap().contains("filter"));
        assert!(!sent[1]["query"].as_str().unwrap().contains("filter"));
    }

    #[test]
    fn a_rejected_settings_field_falls_back_to_settings_str() {
        let refused = json!({ "errors": [ { "message": "Cannot query field \"settings\" on type \"Column\"." } ] });
        let ok = json!({ "data": { "boards": [ { "id": "9", "name": "B", "columns": [], "groups": [],
            "items_page": { "cursor": null, "items": [] } } ] } });
        let (monday, script) = client(vec![(200, refused), (200, ok)]);
        assert_eq!(monday.board("9").unwrap().schema.name, "B");
        let sent = script.sent.lock().unwrap();
        assert!(sent[1]["query"].as_str().unwrap().contains("settings_str"));
    }

    #[test]
    fn errors_become_the_kind_the_ui_explains() {
        assert_eq!(
            error_of(
                401,
                &json!({ "errors": [{ "message": "Not Authenticated" }] })
            ),
            Some(TrackerError::Unauthorized)
        );
        assert_eq!(
            error_of(
                200,
                &json!({ "errors": [{ "message": "Budget", "extensions": { "code": "COMPLEXITY_BUDGET_EXHAUSTED", "retry_in_seconds": 12 } }] })
            ),
            Some(TrackerError::RateLimited { retry_in: 12 })
        );
        assert_eq!(
            error_of(429, &json!({})),
            Some(TrackerError::RateLimited { retry_in: 30 })
        );
        assert_eq!(
            error_of(
                200,
                &json!({ "errors": [{ "message": "Daily", "extensions": { "code": "DAILY_LIMIT_EXCEEDED" } }] })
            ),
            Some(TrackerError::DailyLimit)
        );
        assert_eq!(
            error_of(
                200,
                &json!({ "error_code": "InvalidBoardIdException", "error_message": "Board not found" })
            ),
            Some(TrackerError::Api("monday.com: Board not found".into()))
        );
        assert_eq!(error_of(200, &json!({ "data": {} })), None);
    }

    #[test]
    fn an_item_brings_its_description_and_updates() {
        let mut value = item_json("1", "Stuck", "7");
        value["long"] = json!([{ "text": "Steps: open /login" }, { "text": "" }]);
        value["updates"] = json!([{ "text_body": "Safari only", "created_at": "2026-11-01", "creator": { "name": "Zoë" } }]);
        let (monday, _) = client(vec![(200, json!({ "data": { "items": [value] } }))]);
        let detail = monday.item("1").unwrap();
        assert_eq!(detail.item.board_id, "9");
        assert_eq!(detail.description, "Steps: open /login");
        assert_eq!(detail.comments[0].author, "Zoë");
    }

    #[test]
    fn writes_send_the_item_and_label() {
        let (monday, script) = client(vec![
            (200, json!({ "data": {} })),
            (200, json!({ "data": {} })),
        ]);
        monday
            .comment("1", "PR: https://github.com/x/y/pull/2")
            .unwrap();
        monday.set_status("9", "1", "status", "Review").unwrap();
        let sent = script.sent.lock().unwrap();
        assert_eq!(
            sent[0]["variables"]["body"],
            "PR: https://github.com/x/y/pull/2"
        );
        assert_eq!(
            sent[1]["variables"],
            json!({ "board": "9", "item": "1", "column": "status", "value": "Review" })
        );
    }

    #[test]
    fn items_keep_numbers_dates_dropdowns_relations_and_subitems() {
        let value = json!({
            "id": "1", "name": "Login", "board": { "id": "9" },
            "column_values": [
                { "id": "sp", "type": "numbers", "text": "5" },
                { "id": "due", "type": "date", "text": "2026-12-10" },
                { "id": "type", "type": "dropdown", "text": "Bug, UI" },
                { "id": "empty", "type": "text", "text": "" },
                { "id": "done", "type": "checkbox", "text": "v" },
                { "id": "sprint", "type": "board_relation", "text": null,
                  "linked_item_ids": ["77", 78], "display_value": "Sprint 2, Sprint 3" },
                { "id": "subtasks", "type": "subtasks", "text": "A, B", "subitems_ids": [91, 92] },
                { "id": "notes", "type": "long_text", "text": "x".repeat(400) },
                { "id": "files", "type": "file", "text": "a.png" }
            ]
        });
        let item = parse_item(&value, "");
        assert_eq!(item.cell("sp").unwrap().number(), Some(5.0));
        assert_eq!(
            item.cell("due").unwrap().date(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 10)
        );
        assert_eq!(item.cell("type").unwrap().labels(), ["Bug", "UI"]);
        assert!(item.cell("empty").is_none());
        assert!(item.cell("done").unwrap().checked());
        let sprint = item.cell("sprint").unwrap();
        assert_eq!(
            (sprint.ids.clone(), sprint.text.as_str()),
            (vec!["77".to_owned(), "78".to_owned()], "Sprint 2, Sprint 3")
        );
        assert_eq!(item.subitem_count(), 2);
        assert!(item.cell("notes").unwrap().text.chars().count() <= SHORT_TEXT + 1);
        assert!(item.cell("files").is_none());
        // Caches written before cells load.
        let old = r#"{"provider":"monday","id":"1","boardId":"9","title":"x"}"#;
        assert!(serde_json::from_str::<WorkItem>(old)
            .unwrap()
            .cells
            .is_empty());
    }

    #[test]
    fn relation_columns_remember_their_boards() {
        let board = json!({ "id": "9", "name": "Tasks", "columns": [
            { "id": "sprint", "title": "Sprint", "type": "board_relation", "settings": { "boardIds": [5, 6] } },
            { "id": "epic", "title": "Epic", "type": "board_relation", "settings_str": "{\"boardIds\":[7]}" }
        ] });
        let schema = parse_schema(&board);
        assert_eq!(schema.relation_boards("sprint"), ["5", "6"]);
        assert_eq!(schema.relation_boards("epic"), ["7"]);
        assert!(schema.relation_boards("other").is_empty());
    }

    #[test]
    fn an_api_without_the_new_fragments_gets_the_basic_fields() {
        let refused = json!({ "errors": [ { "message": "Cannot query field \"subitems_ids\" on type \"SubtasksValue\"." } ] });
        let ok = json!({ "data": { "boards": [ { "id": "9", "name": "B", "columns": [], "groups": [],
            "items_page": { "cursor": null, "items": [ item_json("1", "Done", "7") ] } } ] } });
        let (monday, script) = client(vec![(200, refused), (200, ok)]);
        assert_eq!(monday.board("9").unwrap().items.len(), 1);
        let sent = script.sent.lock().unwrap();
        assert!(sent[0]["query"]
            .as_str()
            .unwrap()
            .contains("BoardRelationValue"));
        let second = sent[1]["query"].as_str().unwrap();
        assert!(!second.contains("BoardRelationValue") && second.contains("settings"));
        drop(sent);
        // The client remembers: the next board asks for the basic fields at once.
        script.answers.lock().unwrap().push((
            200,
            json!({ "data": { "boards": [ { "id": "9", "name": "B",
            "columns": [], "groups": [], "items_page": { "cursor": null, "items": [] } } ] } }),
        ));
        monday.board("9").unwrap();
        let sent = script.sent.lock().unwrap();
        assert_eq!(sent.len(), 3);
        assert!(!sent[2]["query"]
            .as_str()
            .unwrap()
            .contains("BoardRelationValue"));
    }

    #[test]
    fn an_item_detail_brings_replies_subitems_and_files() {
        let mut value = item_json("1", "Stuck", "7");
        value["long"] = json!([{ "text": "Full description" }]);
        value["updates"] = json!([{ "id": "u1", "text_body": "Why?", "creator": { "name": "Ali" },
            "replies": [ { "id": "r1", "text_body": "Because", "creator": { "name": "Zoë" } } ] }]);
        value["subitems"] =
            json!([{ "id": "s1", "name": "Paging", "column_values": [ { "text": "Done" } ] }]);
        value["assets"] =
            json!([{ "id": "a1", "name": "mock.png", "url": "https://files/mock.png" }]);
        let (monday, script) = client(vec![(200, json!({ "data": { "items": [value] } }))]);
        let detail = monday.item_detail("1", 99).unwrap();
        assert_eq!(detail.comments[0].id, "u1");
        assert_eq!(detail.comments[0].replies[0].body, "Because");
        assert_eq!(detail.subitems[0].status.as_deref(), Some("Done"));
        assert_eq!(detail.files[0].name, "mock.png");
        assert_eq!(
            script.sent.lock().unwrap()[0]["variables"]["limit"],
            MAX_UPDATES
        );
    }

    #[test]
    fn sprint_board_writes_send_monday_shapes() {
        let ok = || {
            (
                200,
                json!({ "data": { "create_item": { "id": "55" }, "create_update": { "id": "u9" } } }),
            )
        };
        let (monday, script) = client((0..9).map(|_| ok()).collect());
        monday
            .set_people("9", "1", "assignee", &["7".into(), "8".into()])
            .unwrap();
        monday.set_number("9", "1", "sp", Some(3.0)).unwrap();
        monday.set_number("9", "1", "sp", None).unwrap();
        monday
            .set_date(
                "9",
                "1",
                "due",
                chrono::NaiveDate::from_ymd_opt(2026, 12, 1),
            )
            .unwrap();
        monday
            .set_relation("9", "1", "sprint", &["77".into()])
            .unwrap();
        monday.move_item_to_group("1", "g2").unwrap();
        monday.move_item_to_board("15", "g", "1").unwrap();
        let id = monday
            .create_item("9", Some("g"), "New card", &json!({ "sp": "2" }))
            .unwrap();
        assert_eq!(id, "55");
        assert_eq!(monday.post_update("1", "Thanks", Some("u1")).unwrap(), "u9");
        let sent = script.sent.lock().unwrap();
        let vars = |i: usize| sent[i]["variables"].clone();
        assert_eq!(
            vars(0)["value"],
            r#"{"personsAndTeams":[{"id":7,"kind":"person"},{"id":8,"kind":"person"}]}"#
        );
        assert_eq!(vars(1)["value"], "3");
        assert_eq!(vars(2)["value"], "");
        assert_eq!(vars(3)["value"], "2026-12-01");
        assert_eq!(vars(4)["value"], r#"{"item_ids":[77]}"#);
        assert_eq!(vars(5), json!({ "item": "1", "group": "g2" }));
        assert_eq!(vars(6), json!({ "board": "15", "group": "g", "item": "1" }));
        assert_eq!(vars(7)["values"], r#"{"sp":"2"}"#);
        assert_eq!(
            vars(8),
            json!({ "item": "1", "parent": "u1", "body": "Thanks" })
        );
        assert!(sent[8]["query"].as_str().unwrap().contains("parent_id"));
    }
}
