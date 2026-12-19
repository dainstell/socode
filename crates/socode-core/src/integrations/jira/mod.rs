//! Jira Cloud (REST v3 and Jira Software's Agile API) behind [`Tracker`]
//! and, in [`sprint`], the Sprint board's [`super::sprint::SprintTracker`].
//!
//! A scrum board is the board: its columns' statuses are the lanes, in the
//! board's order, and its estimation field the points. Issues are the
//! items, named by their key (`ENG-123`); the Agile API adds each issue's
//! sprint, kept as the [`SPRINT`] column's link. A status changes through
//! the issue's workflow transition to it.
//!
//! The sign-in is the Inbox's (`inbox::jira`): site, email and API token,
//! kept together as this provider's token.
pub mod sprint;

use super::{
    Account, BoardSchema, BoardSnapshot, Cell, Column, Comment, Container, FileRef, Group,
    ItemDetail, PeopleCell, Provider, StatusCell, StatusOption, SubItem, Tracker, TrackerError,
    WorkItem,
};
use base64::Engine as _;
use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

/// Issues per request, and pages per board: a thousand issues at most.
const PAGE: usize = 100;
const MAX_PAGES: usize = 10;
/// Done issues older than this are left out of a board.
const DONE_DAYS: i64 = 120;
pub const MAX_COMMENTS: usize = 50;

/// The columns every board has besides its points field, as (id, title, type).
pub const COLUMNS: [(&str, &str, &str); 8] = [
    ("status", "Status", "status"),
    ("priority", "Priority", "status"),
    ("assignee", "Assignee", "people"),
    ("duedate", "Due date", "date"),
    ("labels", "Labels", "tags"),
    ("issuetype", "Type", "dropdown"),
    ("epic", "Epic", "text"),
    ("subtasks", "Subtasks", "subtasks"),
];

/// The sprint column: an issue's sprints as links, like a monday dev
/// task's sprint relation.
pub const SPRINT: &str = "sprint";

/// The fields a board's issues are asked for, besides the points field.
const FIELDS: &str =
    "summary,status,priority,assignee,duedate,labels,issuetype,parent,subtasks,updated,sprint,closedSprints";

/// Sends one REST request: `(http status, json body)`. Tests answer with a
/// script instead of the network.
pub trait Http: Send + Sync {
    fn send(&self, method: &str, path: &str, body: Option<&Value>) -> Result<(u16, Value), String>;
}

/// The Inbox's Jira sign-in, as the token is kept.
#[derive(Clone, Deserialize)]
pub struct Credentials {
    pub site: String,
    pub email: String,
    pub token: String,
}

struct Ureq {
    agent: ureq::Agent,
    credentials: Credentials,
}

impl Http for Ureq {
    fn send(&self, method: &str, path: &str, body: Option<&Value>) -> Result<(u16, Value), String> {
        let auth = base64::engine::general_purpose::STANDARD.encode(format!(
            "{}:{}",
            self.credentials.email.trim(),
            self.credentials.token.trim()
        ));
        let request = self
            .agent
            .request(method, &format!("{}{path}", self.credentials.site))
            .set("Authorization", &format!("Basic {auth}"))
            .set("Accept", "application/json")
            .set("User-Agent", "SOCode");
        let result = match body {
            Some(body) => request
                .set("Content-Type", "application/json")
                .send_string(&body.to_string()),
            None => request.call(),
        };
        let response = match result {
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

struct Offline;

impl Http for Offline {
    fn send(&self, _: &str, _: &str, _: Option<&Value>) -> Result<(u16, Value), String> {
        Err("offline".into())
    }
}

pub struct Jira {
    site: String,
    http: Box<dyn Http>,
}

impl Jira {
    /// A client from the saved token (the Inbox's credentials as JSON).
    pub fn from_token(token: &str) -> Result<Self, TrackerError> {
        let credentials: Credentials = serde_json::from_str(token).map_err(|_| {
            TrackerError::Api("The Jira sign-in is unreadable; connect Jira again.".into())
        })?;
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(60))
            .build();
        Ok(Self {
            site: credentials.site.trim_end_matches('/').to_owned(),
            http: Box::new(Ureq { agent, credentials }),
        })
    }

    pub fn with_http(site: &str, http: Box<dyn Http>) -> Self {
        Self {
            site: site.trim_end_matches('/').to_owned(),
            http,
        }
    }

    pub fn offline() -> Self {
        Self::with_http("", Box::new(Offline))
    }

    fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, TrackerError> {
        let (status, value) = self
            .http
            .send(method, path, body.as_ref())
            .map_err(TrackerError::Network)?;
        match error_of(status, &value) {
            Some(error) => Err(error),
            None => Ok(value),
        }
    }

    fn get(&self, path: &str) -> Result<Value, TrackerError> {
        self.call("GET", path, None)
    }

    /// The board's configuration: its columns' statuses and its
    /// estimation field.
    fn configuration(&self, board: &str) -> Result<Value, TrackerError> {
        self.get(&format!(
            "/rest/agile/1.0/board/{}/configuration",
            encode(board)
        ))
    }

    /// Updates `fields` of issue `key`.
    fn update(&self, key: &str, fields: Value) -> Result<(), TrackerError> {
        self.call(
            "PUT",
            &format!("/rest/api/3/issue/{}", encode(key)),
            Some(json!({ "fields": fields })),
        )
        .map(drop)
    }

    /// Makes an issue titled `title` in board `board`'s project, of the
    /// project's Task type (else Story, else its first standard type);
    /// answers its key.
    pub fn create_issue(&self, board: &str, title: &str) -> Result<String, TrackerError> {
        let about = self.get(&format!("/rest/agile/1.0/board/{}", encode(board)))?;
        let project = opt_text(&about, "/location/projectKey").ok_or_else(|| {
            TrackerError::Api("The board belongs to no single project to add issues to.".into())
        })?;
        let types = self.get(&format!(
            "/rest/api/3/issue/createmeta/{}/issuetypes",
            encode(&project)
        ))?;
        let types: Vec<Value> = list(types.get("issueTypes").or(types.get("values")))
            .into_iter()
            .filter(|t| t.get("subtask").and_then(Value::as_bool) != Some(true))
            .collect();
        let pick = |name: &str| {
            types
                .iter()
                .find(|t| text(t, "name").eq_ignore_ascii_case(name))
        };
        let kind = pick("Task")
            .or_else(|| pick("Story"))
            .or(types.first())
            .ok_or_else(|| TrackerError::Api("The project has no issue type to use.".into()))?;
        let answer = self.call(
            "POST",
            "/rest/api/3/issue",
            Some(json!({ "fields": {
                "project": { "key": project },
                "summary": title,
                "issuetype": { "id": text(kind, "id") },
            } })),
        )?;
        opt_text(&answer, "key")
            .ok_or_else(|| TrackerError::Api("Jira did not make the issue.".into()))
    }

    /// Moves `keys` into sprint `sprint` (`None`: the backlog).
    pub fn move_issues(&self, keys: &[&str], sprint: Option<&str>) -> Result<(), TrackerError> {
        let path = match sprint {
            Some(sprint) => format!("/rest/agile/1.0/sprint/{}/issue", encode(sprint)),
            None => "/rest/agile/1.0/backlog/issue".to_owned(),
        };
        self.call("POST", &path, Some(json!({ "issues": keys })))
            .map(drop)
    }
}

/// A path segment, escaped.
fn encode(segment: &str) -> String {
    url::form_urlencoded::byte_serialize(segment.as_bytes()).collect()
}

/// Statuses and error bodies as [`TrackerError`]s.
fn error_of(status: u16, value: &Value) -> Option<TrackerError> {
    match status {
        200..=299 => return None,
        401 => return Some(TrackerError::Unauthorized),
        429 => return Some(TrackerError::RateLimited { retry_in: 60 }),
        _ => {}
    }
    let mut messages: Vec<String> = (value.get("errorMessages").and_then(Value::as_array))
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    if let Some(errors) = value.get("errors").and_then(Value::as_object) {
        messages.extend(
            errors
                .iter()
                .filter_map(|(field, m)| Some(format!("{field}: {}", m.as_str()?))),
        );
    }
    Some(TrackerError::Api(match messages.first() {
        Some(_) => messages.join(" "),
        None if status == 403 => "Jira refused: your account lacks permission for this.".into(),
        None if status == 404 => {
            "Jira has no such board, sprint or issue, or you cannot see it.".into()
        }
        None => format!("Jira answered {status}."),
    }))
}

fn text(value: &Value, pointer: &str) -> String {
    let found = if pointer.starts_with('/') {
        value.pointer(pointer)
    } else {
        value.get(pointer)
    };
    match found {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn opt_text(value: &Value, pointer: &str) -> Option<String> {
    Some(text(value, pointer)).filter(|t| !t.is_empty())
}

fn list(value: Option<&Value>) -> Vec<Value> {
    value.and_then(Value::as_array).cloned().unwrap_or_default()
}

/// Jira's status category colors as hex.
fn category_color(name: &str) -> Option<String> {
    Some(
        match name {
            "blue-gray" | "medium-gray" => "#42526e",
            "yellow" => "#0052cc",
            "green" => "#00875a",
            _ => return None,
        }
        .to_owned(),
    )
}

/// The board's points field, if its estimation is a field.
fn points_field(configuration: &Value) -> Option<(String, String)> {
    let field = configuration.pointer("/estimation/field")?;
    let id = opt_text(field, "fieldId")?;
    let title = opt_text(field, "displayName").unwrap_or_else(|| "Story Points".into());
    Some((id, title))
}

/// A board's schema: the fixed columns, its points field, its columns'
/// statuses in order (with `statuses`, the site's statuses by id) and the
/// site's priorities.
fn parse_schema(
    board: &str,
    name: &str,
    url: Option<String>,
    configuration: &Value,
    statuses: &[Value],
    priorities: &[Value],
) -> BoardSchema {
    let mut columns: Vec<Column> = COLUMNS
        .iter()
        .map(|(id, title, kind)| Column {
            id: (*id).into(),
            title: (*title).into(),
            kind: (*kind).into(),
        })
        .collect();
    if let Some((id, title)) = points_field(configuration) {
        // "Story point estimate" says neither "points" nor "estimate" whole.
        let title = if title.to_lowercase().contains("point") {
            "Story Points".to_owned()
        } else {
            title
        };
        columns.push(Column {
            id,
            title,
            kind: "numbers".into(),
        });
    }
    columns.push(Column {
        id: SPRINT.into(),
        title: "Sprint".into(),
        kind: "board_relation".into(),
    });
    let mut options: Vec<StatusOption> = Vec::new();
    let mut ids: Vec<(String, String)> = Vec::new();
    for column in list(configuration.pointer("/columnConfig/columns")) {
        for status in list(column.get("statuses")) {
            let id = text(&status, "id");
            let Some(known) = statuses.iter().find(|s| text(s, "id") == id) else {
                continue;
            };
            let label = text(known, "name");
            if options.iter().any(|o| o.label == label) {
                continue;
            }
            options.push(StatusOption {
                label: label.clone(),
                color: category_color(&text(known, "/statusCategory/colorName")),
                done: text(known, "/statusCategory/key") == "done",
            });
            ids.push((id, label));
        }
    }
    let priorities = priorities
        .iter()
        .map(|p| StatusOption {
            label: text(p, "name"),
            color: opt_text(p, "statusColor"),
            done: false,
        })
        .collect();
    BoardSchema {
        id: board.to_owned(),
        name: name.to_owned(),
        url,
        columns,
        statuses: vec![("status".into(), options), ("priority".into(), priorities)],
        status_ids: vec![("status".into(), ids)],
        status_order: vec!["status".into(), "priority".into()],
        ..Default::default()
    }
}

/// An issue as an item of board `board`; `points` is the board's points field.
fn parse_issue(issue: &Value, board: &str, points: Option<&str>, site: &str) -> WorkItem {
    let fields = issue.get("fields").cloned().unwrap_or(Value::Null);
    let key = text(issue, "key");
    let mut statuses = Vec::new();
    if let Some(status) = opt_text(&fields, "/status/name") {
        statuses.push(StatusCell {
            column: "status".into(),
            label: status,
            color: category_color(&text(&fields, "/status/statusCategory/colorName")),
        });
    }
    if let Some(priority) = opt_text(&fields, "/priority/name") {
        statuses.push(StatusCell {
            column: "priority".into(),
            label: priority,
            color: None,
        });
    }
    let people = match fields.get("assignee").filter(|a| !a.is_null()) {
        Some(assignee) => vec![PeopleCell {
            column: "assignee".into(),
            people: vec![text(assignee, "accountId")],
            names: vec![text(assignee, "displayName")],
        }],
        None => Vec::new(),
    };
    let mut cells = Vec::new();
    let mut cell = |column: &str, kind: &str, text: String, ids: Vec<String>| {
        if !text.is_empty() || !ids.is_empty() {
            cells.push(Cell {
                column: column.into(),
                kind: kind.into(),
                text,
                ids,
            });
        }
    };
    if let Some(points) = points {
        let value = fields.get(points).and_then(Value::as_f64);
        let text = match value {
            Some(n) if n.fract() == 0.0 => format!("{}", n as i64),
            Some(n) => n.to_string(),
            None => String::new(),
        };
        cell(points, "numbers", text, Vec::new());
    }
    cell("duedate", "date", text(&fields, "duedate"), Vec::new());
    let labels: Vec<String> = list(fields.get("labels"))
        .iter()
        .filter_map(|l| l.as_str().map(str::to_owned))
        .collect();
    cell("labels", "tags", labels.join(", "), Vec::new());
    cell(
        "issuetype",
        "dropdown",
        text(&fields, "/issuetype/name"),
        Vec::new(),
    );
    cell(
        "epic",
        "text",
        text(&fields, "/parent/fields/summary"),
        Vec::new(),
    );
    let subtasks: Vec<String> = list(fields.get("subtasks"))
        .iter()
        .map(|s| text(s, "key"))
        .collect();
    cell("subtasks", "subtasks", String::new(), subtasks);
    // The sprint it is in now, and the closed ones it went through.
    let current = fields.get("sprint").filter(|s| !s.is_null());
    let mut sprints: Vec<String> = current.iter().map(|s| text(s, "id")).collect();
    sprints.extend(
        list(fields.get("closedSprints"))
            .iter()
            .map(|s| text(s, "id")),
    );
    cell(
        SPRINT,
        "board_relation",
        current.map(|s| text(s, "name")).unwrap_or_default(),
        sprints,
    );
    WorkItem {
        provider: Provider::Jira,
        url: format!("{site}/browse/{key}"),
        id: key,
        board_id: board.to_owned(),
        title: text(&fields, "summary"),
        group: fields
            .get("parent")
            .filter(|p| !p.is_null())
            .map(|parent| Group {
                id: text(parent, "key"),
                title: text(parent, "/fields/summary"),
                color: None,
            }),
        statuses,
        people,
        updated_at: opt_text(&fields, "updated"),
        cells,
    }
}

fn parse_comment(node: &Value) -> Comment {
    Comment {
        author: opt_text(node, "/author/displayName").unwrap_or_else(|| "Someone".into()),
        body: crate::inbox::jira::jira_rich_text(node.get("body")),
        created_at: opt_text(node, "created"),
        id: text(node, "id"),
        replies: Vec::new(),
    }
}

/// `body` as an Atlassian document of plain paragraphs.
fn document(body: &str) -> Value {
    let paragraphs: Vec<Value> = body
        .split("\n\n")
        .filter(|p| !p.trim().is_empty())
        .map(|p| json!({ "type": "paragraph", "content": [ { "type": "text", "text": p } ] }))
        .collect();
    json!({ "type": "doc", "version": 1, "content": paragraphs })
}

impl Tracker for Jira {
    fn provider(&self) -> Provider {
        Provider::Jira
    }

    fn me(&self) -> Result<Account, TrackerError> {
        let me = self.get("/rest/api/3/myself")?;
        let host = self
            .site
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .to_owned();
        Ok(Account {
            id: text(&me, "accountId"),
            name: text(&me, "displayName"),
            email: text(&me, "emailAddress"),
            team: host.clone(),
            slug: host,
        })
    }

    /// The site's scrum boards.
    fn boards(&self) -> Result<Vec<Container>, TrackerError> {
        let mut boards = Vec::new();
        for page in 0..10 {
            let answer = self.get(&format!(
                "/rest/agile/1.0/board?type=scrum&maxResults=50&startAt={}",
                page * 50
            ))?;
            let values = list(answer.get("values"));
            boards.extend(values.iter().map(|b| {
                Container {
                    id: text(b, "id"),
                    name: text(b, "name"),
                    workspace: opt_text(b, "/location/projectName")
                        .or_else(|| opt_text(b, "/location/displayName")),
                }
            }));
            if answer.get("isLast").and_then(Value::as_bool) != Some(false) || values.is_empty() {
                break;
            }
        }
        Ok(boards)
    }

    /// The board's open issues and those resolved in the last [`DONE_DAYS`] days.
    fn board(&self, id: &str) -> Result<BoardSnapshot, TrackerError> {
        let schema = self.schema(id)?;
        let points = (schema.columns_of("numbers").next()).map(|c| c.id.clone());
        let fields = match &points {
            Some(points) => format!("{FIELDS},{points}"),
            None => FIELDS.to_owned(),
        };
        let jql = format!("statusCategory != Done OR resolved >= -{DONE_DAYS}d");
        let jql: String = url::form_urlencoded::byte_serialize(jql.as_bytes()).collect();
        let mut items = Vec::new();
        let mut truncated = false;
        for page in 0..MAX_PAGES {
            let answer = self.get(&format!(
                "/rest/agile/1.0/board/{}/issue?jql={jql}&fields={fields}&maxResults={PAGE}&startAt={}",
                encode(id),
                page * PAGE
            ))?;
            let issues = list(answer.get("issues"));
            items.extend(
                issues
                    .iter()
                    .map(|i| parse_issue(i, id, points.as_deref(), &self.site)),
            );
            let total = answer.get("total").and_then(Value::as_u64).unwrap_or(0) as usize;
            if issues.is_empty() || (page + 1) * PAGE >= total {
                break;
            }
            if page + 1 == MAX_PAGES {
                truncated = true;
            }
        }
        Ok(BoardSnapshot {
            schema,
            items,
            fetched_at: crate::time::now_ms(),
            truncated,
        })
    }

    fn schema(&self, board: &str) -> Result<BoardSchema, TrackerError> {
        let configuration = self.configuration(board)?;
        let statuses = self.get("/rest/api/3/status")?;
        let priorities = self.get("/rest/api/3/priority")?;
        let name = text(&configuration, "name");
        let url = Some(format!(
            "{}/secure/RapidBoard.jspa?rapidView={}",
            self.site,
            encode(board)
        ));
        Ok(parse_schema(
            board,
            &name,
            url,
            &configuration,
            &list(Some(&statuses)),
            &list(Some(&priorities)),
        ))
    }

    fn item(&self, id: &str) -> Result<ItemDetail, TrackerError> {
        self.item_detail(id, 10)
    }

    fn item_detail(&self, id: &str, updates: usize) -> Result<ItemDetail, TrackerError> {
        let issue = self.get(&format!(
            "/rest/api/3/issue/{}?fields={FIELDS},description,attachment",
            encode(id)
        ))?;
        let fields = issue.get("fields").cloned().unwrap_or(Value::Null);
        Ok(ItemDetail {
            item: parse_issue(&issue, "", None, &self.site),
            description: crate::inbox::jira::jira_rich_text(fields.get("description")),
            comments: self.updates(id, updates)?,
            subitems: list(fields.get("subtasks"))
                .iter()
                .map(|s| SubItem {
                    id: text(s, "key"),
                    title: text(s, "/fields/summary"),
                    status: opt_text(s, "/fields/status/name"),
                })
                .collect(),
            files: list(fields.get("attachment"))
                .iter()
                .map(|a| FileRef {
                    name: text(a, "filename"),
                    url: text(a, "content"),
                })
                .collect(),
        })
    }

    /// The newest comments first.
    fn updates(&self, item: &str, limit: usize) -> Result<Vec<Comment>, TrackerError> {
        let answer = self.get(&format!(
            "/rest/api/3/issue/{}/comment?orderBy=-created&maxResults={}",
            encode(item),
            limit.clamp(1, MAX_COMMENTS)
        ))?;
        Ok(list(answer.get("comments"))
            .iter()
            .map(parse_comment)
            .collect())
    }

    fn comment(&self, item: &str, body: &str) -> Result<(), TrackerError> {
        self.post_update(item, body, None).map(drop)
    }

    /// Jira comments have no replies; one to a comment is a new comment.
    fn post_update(
        &self,
        item: &str,
        body: &str,
        _parent: Option<&str>,
    ) -> Result<String, TrackerError> {
        let answer = self.call(
            "POST",
            &format!("/rest/api/3/issue/{}/comment", encode(item)),
            Some(json!({ "body": document(body) })),
        )?;
        Ok(text(&answer, "id"))
    }

    /// The workflow transition to the status named `label`, or the
    /// priority (`priority`).
    fn set_status(
        &self,
        board: &str,
        item: &str,
        column: &str,
        label: &str,
    ) -> Result<(), TrackerError> {
        if column == "priority" {
            return self.set_value(board, item, column, label);
        }
        let path = format!("/rest/api/3/issue/{}/transitions", encode(item));
        let answer = self.get(&path)?;
        let transition = list(answer.get("transitions"))
            .into_iter()
            .find(|t| text(t, "/to/name").eq_ignore_ascii_case(label))
            .ok_or_else(|| {
                TrackerError::Api(format!(
                    "The workflow does not let {item} move to \"{label}\" from where it is."
                ))
            })?;
        self.call(
            "POST",
            &path,
            Some(json!({ "transition": { "id": text(&transition, "id") } })),
        )
        .map(drop)
    }

    fn set_value(
        &self,
        _board: &str,
        item: &str,
        column: &str,
        value: &str,
    ) -> Result<(), TrackerError> {
        match column {
            "priority" if !value.trim().is_empty() => {
                self.update(item, json!({ "priority": { "name": value.trim() } }))
            }
            "priority" => Err(TrackerError::Api(
                "A Jira issue always has a priority.".into(),
            )),
            _ => Err(super::unsupported(Provider::Jira, "change this field")),
        }
    }

    /// The assignee: Jira issues have one; empty unassigns.
    fn set_people(
        &self,
        _board: &str,
        item: &str,
        _column: &str,
        users: &[String],
    ) -> Result<(), TrackerError> {
        self.call(
            "PUT",
            &format!("/rest/api/3/issue/{}/assignee", encode(item)),
            Some(json!({ "accountId": users.first() })),
        )
        .map(drop)
    }

    /// The points field `column`; `None` clears it.
    fn set_number(
        &self,
        _board: &str,
        item: &str,
        column: &str,
        value: Option<f64>,
    ) -> Result<(), TrackerError> {
        self.update(item, json!({ column: value }))
    }

    fn set_date(
        &self,
        _board: &str,
        item: &str,
        _column: &str,
        value: Option<NaiveDate>,
    ) -> Result<(), TrackerError> {
        self.update(
            item,
            json!({ "duedate": value.map(|d| d.format("%Y-%m-%d").to_string()) }),
        )
    }

    fn set_title(&self, _board: &str, item: &str, title: &str) -> Result<(), TrackerError> {
        self.update(item, json!({ "summary": title }))
    }

    fn set_description(&self, _board: &str, item: &str, text: &str) -> Result<(), TrackerError> {
        self.update(item, json!({ "description": document(text) }))
    }

    fn delete_item(&self, _board: &str, item: &str) -> Result<(), TrackerError> {
        self.call(
            "DELETE",
            &format!("/rest/api/3/issue/{}", encode(item)),
            None,
        )
        .map(drop)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A sent request: method, path and body.
    type Sent = (String, String, Option<Value>);

    /// Answers requests by path prefix and keeps what was sent.
    #[derive(Clone, Default)]
    pub(crate) struct Script {
        pub answers: Arc<Mutex<Vec<(String, u16, Value)>>>,
        pub sent: Arc<Mutex<Vec<Sent>>>,
    }

    impl Script {
        pub(crate) fn answer(&self, path: &str, value: Value) {
            self.answers
                .lock()
                .unwrap()
                .push((path.to_owned(), 200, value));
        }
    }

    impl Http for Script {
        fn send(
            &self,
            method: &str,
            path: &str,
            body: Option<&Value>,
        ) -> Result<(u16, Value), String> {
            self.sent
                .lock()
                .unwrap()
                .push((method.to_owned(), path.to_owned(), body.cloned()));
            let mut answers = self.answers.lock().unwrap();
            match answers
                .iter()
                .position(|(p, _, _)| path.starts_with(p.as_str()))
            {
                Some(ix) => {
                    let (_, status, value) = answers.remove(ix);
                    Ok((status, value))
                }
                None => Ok((404, Value::Null)),
            }
        }
    }

    pub(crate) fn client() -> (Jira, Script) {
        let script = Script::default();
        (
            Jira::with_http("https://acme.atlassian.net", Box::new(script.clone())),
            script,
        )
    }

    pub(crate) fn answer_schema(script: &Script) {
        script.answer(
            "/rest/agile/1.0/board/7/configuration",
            json!({ "name": "ENG board",
                "columnConfig": { "columns": [
                    { "name": "To Do", "statuses": [ { "id": "1" } ] },
                    { "name": "Doing", "statuses": [ { "id": "3" }, { "id": "4" } ] },
                    { "name": "Done", "statuses": [ { "id": "10" } ] } ] },
                "estimation": { "type": "field", "field": { "fieldId": "customfield_10016", "displayName": "Story point estimate" } } }),
        );
        script.answer(
            "/rest/api/3/status",
            json!([
                { "id": "1", "name": "To Do", "statusCategory": { "key": "new", "colorName": "blue-gray" } },
                { "id": "3", "name": "In Progress", "statusCategory": { "key": "indeterminate", "colorName": "yellow" } },
                { "id": "4", "name": "In Review", "statusCategory": { "key": "indeterminate", "colorName": "yellow" } },
                { "id": "10", "name": "Done", "statusCategory": { "key": "done", "colorName": "green" } }
            ]),
        );
        script.answer(
            "/rest/api/3/priority",
            json!([ { "name": "High", "statusColor": "#ff5630" }, { "name": "Low", "statusColor": "#36b37e" } ]),
        );
    }

    pub(crate) fn issue(key: &str, status: &str, sprint: Option<&str>, closed: &[&str]) -> Value {
        json!({ "key": key, "fields": {
            "summary": format!("Issue {key}"),
            "status": { "name": status, "statusCategory": { "colorName": "yellow" } },
            "priority": { "name": "High" },
            "assignee": { "accountId": "a1", "displayName": "Zoë" },
            "duedate": "2026-12-20", "labels": ["backend"],
            "issuetype": { "name": "Story" },
            "parent": { "key": "ENG-1", "fields": { "summary": "Login" } },
            "subtasks": [ { "key": "ENG-99" } ],
            "updated": "2026-12-10T10:00:00.000+0000",
            "customfield_10016": 5.0,
            "sprint": sprint.map(|id| json!({ "id": id.parse::<u64>().unwrap(), "name": "ENG Sprint 14" })),
            "closedSprints": closed.iter().map(|id| json!({ "id": id.parse::<u64>().unwrap() })).collect::<Vec<_>>()
        } })
    }

    #[test]
    fn a_scrum_board_becomes_a_board_whose_columns_the_roles_find() {
        let (client, script) = client();
        answer_schema(&script);
        script.answer(
            "/rest/agile/1.0/board/7/issue",
            json!({ "total": 1, "issues": [ issue("ENG-2", "In Progress", Some("14"), &["13"]) ] }),
        );
        let snapshot = client.board("7").unwrap();
        let schema = &snapshot.schema;
        let lanes: Vec<&str> = (schema.status_options("status").iter())
            .map(|o| o.label.as_str())
            .collect();
        assert_eq!(lanes, ["To Do", "In Progress", "In Review", "Done"]);
        assert!(schema.status_options("status")[3].done);
        let roles = crate::integrations::BoardRoles::detect(schema);
        assert_eq!(roles.status.as_deref(), Some("status"));
        assert_eq!(roles.priority.as_deref(), Some("priority"));
        assert_eq!(roles.people.as_deref(), Some("assignee"));
        assert_eq!(roles.points.as_deref(), Some("customfield_10016"));
        assert_eq!(roles.due.as_deref(), Some("duedate"));
        assert_eq!(roles.kind.as_deref(), Some("issuetype"));
        assert_eq!(roles.epic.as_deref(), Some("epic"));
        let item = &snapshot.items[0];
        assert_eq!((item.provider, item.id.as_str()), (Provider::Jira, "ENG-2"));
        assert_eq!(item.url, "https://acme.atlassian.net/browse/ENG-2");
        assert_eq!(item.cell("customfield_10016").unwrap().number(), Some(5.0));
        assert_eq!(item.cell(SPRINT).unwrap().ids, ["14", "13"]);
        assert_eq!(item.branch_name(), "eng-2-issue-eng-2");
        let sent = script.sent.lock().unwrap();
        let issues = &sent.last().unwrap().1;
        assert!(
            issues.contains("fields=") && issues.contains("customfield_10016"),
            "{issues}"
        );
        assert!(issues.contains("jql=statusCategory"), "{issues}");
    }

    #[test]
    fn edits_go_through_transitions_and_field_updates() {
        let (client, script) = client();
        script.answer(
            "/rest/api/3/issue/ENG-2/transitions",
            json!({ "transitions": [ { "id": "21", "to": { "name": "In Review" } } ] }),
        );
        for _ in 0..6 {
            script.answer("/rest/", Value::Null);
        }
        client
            .set_status("7", "ENG-2", "status", "in review")
            .unwrap();
        client.set_status("7", "ENG-2", "priority", "High").unwrap();
        client
            .set_people("7", "ENG-2", "assignee", &["a2".into()])
            .unwrap();
        client
            .set_number("7", "ENG-2", "customfield_10016", Some(3.0))
            .unwrap();
        client.set_date("7", "ENG-2", "duedate", None).unwrap();
        client.move_issues(&["ENG-2"], None).unwrap();
        let sent = script.sent.lock().unwrap();
        let body = |i: usize| sent[i].2.clone().unwrap();
        assert_eq!(
            (sent[1].0.as_str(), body(1)),
            ("POST", json!({ "transition": { "id": "21" } }))
        );
        assert_eq!(
            body(2),
            json!({ "fields": { "priority": { "name": "High" } } })
        );
        assert_eq!(
            (sent[3].1.as_str(), body(3)),
            (
                "/rest/api/3/issue/ENG-2/assignee",
                json!({ "accountId": "a2" })
            )
        );
        assert_eq!(body(4), json!({ "fields": { "customfield_10016": 3.0 } }));
        assert_eq!(body(5), json!({ "fields": { "duedate": null } }));
        assert_eq!(
            (sent[6].1.as_str(), body(6)),
            (
                "/rest/agile/1.0/backlog/issue",
                json!({ "issues": ["ENG-2"] })
            )
        );
        assert!(client.set_value("7", "ENG-2", "labels", "x").is_err());
    }

    #[test]
    fn errors_say_what_went_wrong() {
        assert_eq!(
            error_of(401, &Value::Null),
            Some(TrackerError::Unauthorized)
        );
        assert!(matches!(
            error_of(429, &Value::Null),
            Some(TrackerError::RateLimited { .. })
        ));
        let body = json!({ "errorMessages": ["Issue does not exist"], "errors": {} });
        assert_eq!(
            error_of(404, &body),
            Some(TrackerError::Api("Issue does not exist".into()))
        );
        assert_eq!(error_of(204, &Value::Null), None);
        let comment = document("First.\n\nSecond.");
        assert_eq!(comment["content"].as_array().unwrap().len(), 2);
    }
}
