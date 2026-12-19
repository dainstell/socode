//! Linear's GraphQL API (`api.linear.app/graphql`) behind [`Tracker`] and,
//! in [`sprint`], the Sprint board's [`super::sprint::SprintTracker`].
//!
//! Linear has teams, not boards: a team is the board ([`Container`]), its
//! workflow states are the status labels, and its issues the items, named
//! by their identifier (`ENG-123`), which every call takes in place of the
//! issue's id. Fields become the columns a monday board would have
//! ([`COLUMNS`]), so the Sprint board's roles find them by title.
//!
//! The token is a personal API key, shared with the Inbox's Linear
//! (`inbox::linear`).
pub mod sprint;

use super::{
    Account, BoardSchema, BoardSnapshot, Cell, Column, Comment, Container, FileRef, Group,
    ItemDetail, Offline, PeopleCell, Provider, StatusCell, StatusOption, SubItem, Tracker,
    TrackerError, Transport, WorkItem,
};
use chrono::NaiveDate;
use serde_json::{json, Value};
use std::time::Duration;

const ENDPOINT: &str = "https://api.linear.app/graphql";
/// Issues per request, and pages per team: a thousand issues at most.
const PAGE: usize = 100;
const MAX_PAGES: usize = 10;
/// Done issues older than this are left out of a team's board.
const DONE_DAYS: i64 = 120;
/// The most comments an issue's detail asks for.
pub const MAX_COMMENTS: usize = 50;

/// The columns every team has, as (id, title, type).
pub const COLUMNS: [(&str, &str, &str); 8] = [
    ("status", "Status", "status"),
    ("priority", "Priority", "status"),
    ("assignee", "Assignee", "people"),
    ("estimate", "Estimate", "numbers"),
    ("due", "Due date", "date"),
    ("labels", "Labels", "tags"),
    ("project", "Project", "dropdown"),
    ("subtasks", "Sub-issues", "subtasks"),
];

/// The cycle column: an issue's cycle as a link (`ids`), like a monday dev
/// task's sprint relation.
pub const CYCLE_COLUMN: &str = "cycle";

/// Linear's priorities, by number (0 is none), with their colors.
const PRIORITIES: [(&str, &str); 5] = [
    ("No priority", "#95a2b3"),
    ("Urgent", "#eb5757"),
    ("High", "#f2994a"),
    ("Medium", "#f2c94c"),
    ("Low", "#5e6ad2"),
];

const ISSUE_FIELDS: &str = "id identifier title url updatedAt priority priorityLabel estimate \
     dueDate state { id name color type } assignee { id name displayName } \
     labels(first: 10) { nodes { name } } cycle { id name number } project { id name } \
     children(first: 25) { nodes { id identifier } }";

struct Http(ureq::Agent);

impl Transport for Http {
    fn post(&self, token: &str, body: &Value) -> Result<(u16, Value), String> {
        let response = match self
            .0
            .post(ENDPOINT)
            .set("Authorization", authorization(token))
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

/// A personal API key goes as it is; an OAuth token pasted with `Bearer`
/// keeps it.
fn authorization(token: &str) -> &str {
    token.trim()
}

pub struct Linear {
    token: String,
    transport: Box<dyn Transport>,
}

impl Linear {
    pub fn new(token: String) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(60))
            .build();
        Self::with_transport(token, Box::new(Http(agent)))
    }

    pub fn with_transport(token: String, transport: Box<dyn Transport>) -> Self {
        Self { token, transport }
    }

    /// A client that never reaches Linear: reads fall back to the cache.
    pub fn offline() -> Self {
        Self::with_transport(String::new(), Box::new(Offline))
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

    /// Updates issue `item` with `input` (`IssueUpdateInput`).
    fn update(&self, item: &str, input: Value) -> Result<(), TrackerError> {
        let data = self.query(
            "mutation ($id: String!, $input: IssueUpdateInput!) { \
               issueUpdate(id: $id, input: $input) { success } }",
            json!({ "id": item, "input": input }),
        )?;
        succeeded(&data, "issueUpdate")
    }

    /// A team's workflow states, in workflow order.
    fn states(&self, team: &str) -> Result<Vec<Value>, TrackerError> {
        let data = self.query(
            "query ($id: String!) { team(id: $id) { states { nodes { id name color type position } } } }",
            json!({ "id": team }),
        )?;
        let mut states = nodes(data.pointer("/team/states"));
        sort_states(&mut states);
        Ok(states)
    }

    /// Moves `item` into cycle `cycle` (`None`: out of every cycle).
    pub fn set_cycle(&self, item: &str, cycle: Option<&str>) -> Result<(), TrackerError> {
        self.update(item, json!({ "cycleId": cycle }))
    }

    /// The team's schema and its first page of issues.
    fn team(&self, id: &str) -> Result<Value, TrackerError> {
        let data = self.query(
            "query ($id: String!) { organization { urlKey } team(id: $id) { id key name \
               states { nodes { id name color type position } } } }",
            json!({ "id": id }),
        )?;
        if data.get("team").is_none_or(Value::is_null) {
            return Err(TrackerError::Api(
                "That team is gone, or you have no access to it.".into(),
            ));
        }
        Ok(data)
    }

    fn issues_page(
        &self,
        team: &str,
        since: &str,
        after: Option<&str>,
    ) -> Result<(Vec<Value>, Option<String>), TrackerError> {
        let data = self.query(
            &format!(
                "query ($filter: IssueFilter, $first: Int!, $after: String) {{ \
                   issues(filter: $filter, first: $first, after: $after) {{ \
                     pageInfo {{ hasNextPage endCursor }} nodes {{ {ISSUE_FIELDS} }} }} }}"
            ),
            json!({
                "filter": {
                    "team": { "id": { "eq": team } },
                    "canceledAt": { "null": true },
                    "or": [
                        { "completedAt": { "null": true } },
                        { "completedAt": { "gt": since } },
                    ],
                },
                "first": PAGE,
                "after": after,
            }),
        )?;
        let issues = data.get("issues").cloned().unwrap_or(Value::Null);
        let next = issues
            .pointer("/pageInfo/hasNextPage")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            .then(|| text(&issues, "/pageInfo/endCursor"))
            .filter(|c| !c.is_empty());
        Ok((nodes(Some(&issues)), next))
    }
}

/// `errors` and HTTP statuses as [`TrackerError`]s.
fn error_of(status: u16, value: &Value) -> Option<TrackerError> {
    let errors: Vec<&Value> = (value.get("errors").and_then(Value::as_array))
        .into_iter()
        .flatten()
        .collect();
    let code = |e: &&Value| {
        e.pointer("/extensions/code")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_uppercase()
    };
    let has = |needle: &str| errors.iter().any(|e| code(e) == needle);
    if status == 401 || has("AUTHENTICATION_ERROR") {
        return Some(TrackerError::Unauthorized);
    }
    if status == 429 || has("RATELIMITED") {
        return Some(TrackerError::RateLimited { retry_in: 60 });
    }
    if let Some(error) = errors.first() {
        let message = (error.pointer("/extensions/userPresentableMessage"))
            .or_else(|| error.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("Linear refused the request.");
        return Some(TrackerError::Api(message.to_owned()));
    }
    if status >= 400 {
        return Some(TrackerError::Api(format!("Linear answered {status}.")));
    }
    None
}

fn succeeded(data: &Value, field: &str) -> Result<(), TrackerError> {
    match data
        .pointer(&format!("/{field}/success"))
        .and_then(Value::as_bool)
    {
        Some(true) => Ok(()),
        _ => Err(TrackerError::Api("Linear did not make the change.".into())),
    }
}

fn nodes(value: Option<&Value>) -> Vec<Value> {
    value
        .and_then(|v| v.get("nodes"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// The string at `pointer` (`/a/b`, or a plain key), empty when missing.
fn text(value: &Value, pointer: &str) -> String {
    let found = if pointer.starts_with('/') {
        value.pointer(pointer)
    } else {
        value.get(pointer)
    };
    found.and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn opt_text(value: &Value, pointer: &str) -> Option<String> {
    Some(text(value, pointer)).filter(|t| !t.is_empty())
}

/// Backlog, unstarted, started, completed, canceled; by position within.
fn sort_states(states: &mut [Value]) {
    let rank = |state: &Value| match text(state, "type").as_str() {
        "triage" => 0,
        "backlog" => 1,
        "unstarted" => 2,
        "started" => 3,
        "completed" => 4,
        "canceled" => 5,
        _ => 3,
    };
    states.sort_by(|a, b| {
        let position = |s: &Value| s.get("position").and_then(Value::as_f64).unwrap_or(0.0);
        rank(a)
            .cmp(&rank(b))
            .then(position(a).total_cmp(&position(b)))
    });
}

fn is_done_type(kind: &str) -> bool {
    matches!(kind, "completed" | "canceled")
}

/// A number as text: `3`, `2.5`.
fn number_text(value: &Value) -> String {
    match value.as_f64() {
        Some(n) if n.fract() == 0.0 => format!("{}", n as i64),
        Some(n) => n.to_string(),
        None => String::new(),
    }
}

/// A team's schema: the fixed columns, its states, priorities and cycles.
fn parse_schema(data: &Value) -> BoardSchema {
    let team = data.get("team").cloned().unwrap_or(Value::Null);
    let mut states = nodes(team.get("states"));
    sort_states(&mut states);
    let options: Vec<StatusOption> = states
        .iter()
        .map(|s| StatusOption {
            label: text(s, "name"),
            color: opt_text(s, "color"),
            done: is_done_type(&text(s, "type")),
        })
        .collect();
    let priorities: Vec<StatusOption> = PRIORITIES
        .iter()
        .map(|(label, color)| StatusOption {
            label: (*label).into(),
            color: Some((*color).into()),
            done: false,
        })
        .collect();
    let mut columns: Vec<Column> = COLUMNS
        .iter()
        .map(|(id, title, kind)| Column {
            id: (*id).into(),
            title: (*title).into(),
            kind: (*kind).into(),
        })
        .collect();
    columns.push(Column {
        id: CYCLE_COLUMN.into(),
        title: "Cycle".into(),
        kind: "board_relation".into(),
    });
    let id = text(&team, "id");
    let org = text(data, "/organization/urlKey");
    let key = text(&team, "key");
    BoardSchema {
        url: (!org.is_empty() && !key.is_empty())
            .then(|| format!("https://linear.app/{org}/team/{key}/active")),
        id,
        name: text(&team, "name"),
        columns,
        groups: Vec::new(),
        statuses: vec![("status".into(), options), ("priority".into(), priorities)],
        status_ids: vec![(
            "status".into(),
            states
                .iter()
                .map(|s| (text(s, "id"), text(s, "name")))
                .collect(),
        )],
        status_order: vec!["status".into(), "priority".into()],
        ..Default::default()
    }
}

/// An issue as an item of team `team`.
fn parse_issue(issue: &Value, team: &str) -> WorkItem {
    let mut statuses = Vec::new();
    if let Some(state) = issue.get("state").filter(|s| !s.is_null()) {
        statuses.push(StatusCell {
            column: "status".into(),
            label: text(state, "name"),
            color: opt_text(state, "color"),
        });
    }
    let priority = issue.get("priority").and_then(Value::as_u64).unwrap_or(0) as usize;
    if priority > 0 {
        let (label, color) = PRIORITIES[priority.min(PRIORITIES.len() - 1)];
        statuses.push(StatusCell {
            column: "priority".into(),
            label: opt_text(issue, "priorityLabel").unwrap_or_else(|| label.into()),
            color: Some(color.into()),
        });
    }
    let people = match issue.get("assignee").filter(|a| !a.is_null()) {
        Some(assignee) => vec![PeopleCell {
            column: "assignee".into(),
            people: vec![text(assignee, "id")],
            names: vec![opt_text(assignee, "displayName").unwrap_or_else(|| text(assignee, "name"))],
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
    cell(
        "estimate",
        "numbers",
        issue.get("estimate").map(number_text).unwrap_or_default(),
        Vec::new(),
    );
    cell("due", "date", text(issue, "dueDate"), Vec::new());
    let labels: Vec<String> = (nodes(issue.get("labels")).iter())
        .map(|l| text(l, "name"))
        .collect();
    cell("labels", "tags", labels.join(", "), Vec::new());
    cell(
        "project",
        "dropdown",
        text(issue, "/project/name"),
        Vec::new(),
    );
    let children: Vec<String> = (nodes(issue.get("children")).iter())
        .map(|c| opt_text(c, "identifier").unwrap_or_else(|| text(c, "id")))
        .collect();
    cell("subtasks", "subtasks", String::new(), children);
    if let Some(cycle) = issue.get("cycle").filter(|c| !c.is_null()) {
        let name = opt_text(cycle, "name").unwrap_or_else(|| {
            let number = number_text(cycle.get("number").unwrap_or(&Value::Null));
            format!("Cycle {number}")
        });
        cell(
            CYCLE_COLUMN,
            "board_relation",
            name,
            vec![text(cycle, "id")],
        );
    }
    WorkItem {
        provider: Provider::Linear,
        id: opt_text(issue, "identifier").unwrap_or_else(|| text(issue, "id")),
        board_id: team.to_owned(),
        title: text(issue, "title"),
        url: text(issue, "url"),
        group: issue
            .get("project")
            .filter(|p| !p.is_null())
            .map(|p| Group {
                id: text(p, "id"),
                title: text(p, "name"),
                color: None,
            }),
        statuses,
        people,
        updated_at: opt_text(issue, "updatedAt"),
        cells,
    }
}

fn parse_comment(node: &Value) -> Comment {
    Comment {
        author: opt_text(node, "/user/displayName")
            .or_else(|| opt_text(node, "/user/name"))
            .unwrap_or_else(|| "Someone".into()),
        body: text(node, "body"),
        created_at: opt_text(node, "createdAt"),
        id: text(node, "id"),
        replies: Vec::new(),
    }
}

/// Comments as threads: top-level ones newest first, replies oldest first
/// under the comment they answer.
fn threads(list: &[Value]) -> Vec<Comment> {
    let mut roots: Vec<Comment> = list
        .iter()
        .filter(|c| c.get("parent").is_none_or(Value::is_null))
        .map(parse_comment)
        .collect();
    roots.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    let mut replies: Vec<(String, Comment)> = list
        .iter()
        .filter_map(|c| Some((opt_text(c, "/parent/id")?, parse_comment(c))))
        .collect();
    replies.sort_by(|a, b| a.1.created_at.cmp(&b.1.created_at));
    for (parent, reply) in replies {
        if let Some(root) = roots.iter_mut().find(|r| r.id == parent) {
            root.replies.push(reply);
        }
    }
    roots
}

const COMMENT_FIELDS: &str = "id body createdAt user { name displayName } parent { id }";

impl Tracker for Linear {
    fn provider(&self) -> Provider {
        Provider::Linear
    }

    fn me(&self) -> Result<Account, TrackerError> {
        let data = self.query(
            "query { viewer { id name displayName email organization { name urlKey } } }",
            json!({}),
        )?;
        let viewer = data
            .get("viewer")
            .filter(|v| !v.is_null())
            .ok_or_else(|| TrackerError::Api("Linear sent no user".into()))?;
        Ok(Account {
            id: text(viewer, "id"),
            name: opt_text(viewer, "displayName").unwrap_or_else(|| text(viewer, "name")),
            email: text(viewer, "email"),
            team: text(viewer, "/organization/name"),
            slug: text(viewer, "/organization/urlKey"),
        })
    }

    /// The teams the user is in.
    fn boards(&self) -> Result<Vec<Container>, TrackerError> {
        let data = self.query(
            "query { organization { name } teams(first: 250) { nodes { id key name } } }",
            json!({}),
        )?;
        let org = opt_text(&data, "/organization/name");
        Ok(nodes(data.get("teams"))
            .iter()
            .map(|t| Container {
                id: text(t, "id"),
                name: text(t, "name"),
                workspace: org.clone(),
            })
            .collect())
    }

    /// A team's open issues and those done in the last [`DONE_DAYS`] days.
    fn board(&self, id: &str) -> Result<BoardSnapshot, TrackerError> {
        let schema = parse_schema(&self.team(id)?);
        let since = (chrono::Utc::now() - chrono::Duration::days(DONE_DAYS)).to_rfc3339();
        let mut items = Vec::new();
        let mut after: Option<String> = None;
        let mut truncated = false;
        for page in 0..MAX_PAGES {
            let (issues, next) = self.issues_page(&schema.id, &since, after.as_deref())?;
            items.extend(issues.iter().map(|i| parse_issue(i, &schema.id)));
            match next {
                Some(cursor) if page + 1 < MAX_PAGES => after = Some(cursor),
                Some(_) => truncated = true,
                None => break,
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
        self.team(board).map(|data| parse_schema(&data))
    }

    fn item(&self, id: &str) -> Result<ItemDetail, TrackerError> {
        self.item_detail(id, 10)
    }

    fn item_detail(&self, id: &str, updates: usize) -> Result<ItemDetail, TrackerError> {
        let data = self.query(
            &format!(
                "query ($id: String!, $comments: Int!) {{ issue(id: $id) {{ {ISSUE_FIELDS} \
                   team {{ id }} description \
                   comments(first: $comments) {{ nodes {{ {COMMENT_FIELDS} }} }} \
                   children(first: 50) {{ nodes {{ identifier title state {{ name }} }} }} \
                   attachments(first: 25) {{ nodes {{ title url }} }} }} }}"
            ),
            json!({ "id": id, "comments": updates.clamp(1, MAX_COMMENTS) }),
        )?;
        let issue = data.get("issue").filter(|i| !i.is_null()).ok_or_else(|| {
            TrackerError::Api("That issue is gone, or you have no access to it.".into())
        })?;
        Ok(ItemDetail {
            item: parse_issue(issue, &text(issue, "/team/id")),
            description: text(issue, "description"),
            comments: threads(&nodes(issue.get("comments"))),
            subitems: nodes(issue.get("children"))
                .iter()
                .map(|c| SubItem {
                    id: text(c, "identifier"),
                    title: text(c, "title"),
                    status: opt_text(c, "/state/name"),
                })
                .collect(),
            files: nodes(issue.get("attachments"))
                .iter()
                .map(|a| FileRef {
                    name: text(a, "title"),
                    url: text(a, "url"),
                })
                .collect(),
        })
    }

    fn updates(&self, item: &str, limit: usize) -> Result<Vec<Comment>, TrackerError> {
        let data = self.query(
            &format!(
                "query ($id: String!, $comments: Int!) {{ issue(id: $id) {{ id \
                   comments(first: $comments) {{ nodes {{ {COMMENT_FIELDS} }} }} }} }}"
            ),
            json!({ "id": item, "comments": limit.clamp(1, MAX_COMMENTS) }),
        )?;
        Ok(threads(&nodes(data.pointer("/issue/comments"))))
    }

    fn comment(&self, item: &str, body: &str) -> Result<(), TrackerError> {
        self.post_update(item, body, None).map(drop)
    }

    fn post_update(
        &self,
        item: &str,
        body: &str,
        parent: Option<&str>,
    ) -> Result<String, TrackerError> {
        let mut input = json!({ "issueId": item, "body": body });
        if let Some(parent) = parent {
            input["parentId"] = json!(parent);
        }
        let data = self.query(
            "mutation ($input: CommentCreateInput!) { commentCreate(input: $input) { success comment { id } } }",
            json!({ "input": input }),
        )?;
        succeeded(&data, "commentCreate")?;
        Ok(text(&data, "/commentCreate/comment/id"))
    }

    /// The state named `label` (`status`), or the priority (`priority`).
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
        let states = self.states(board)?;
        let state = states
            .iter()
            .find(|s| text(s, "name").eq_ignore_ascii_case(label))
            .ok_or_else(|| TrackerError::Api(format!("The team has no \"{label}\" state.")))?;
        self.update(item, json!({ "stateId": text(state, "id") }))
    }

    /// Priority by label; empty is "No priority". Other fields have no
    /// plain-text form.
    fn set_value(
        &self,
        _board: &str,
        item: &str,
        column: &str,
        value: &str,
    ) -> Result<(), TrackerError> {
        match column {
            "priority" => {
                let value = value.trim();
                let priority = if value.is_empty() {
                    Some(0)
                } else {
                    PRIORITIES
                        .iter()
                        .position(|(label, _)| label.eq_ignore_ascii_case(value))
                };
                let priority = priority
                    .ok_or_else(|| TrackerError::Api(format!("\"{value}\" is no priority.")))?;
                self.update(item, json!({ "priority": priority }))
            }
            _ => Err(super::unsupported(Provider::Linear, "change this field")),
        }
    }

    /// The assignee: Linear issues have one; empty unassigns.
    fn set_people(
        &self,
        _board: &str,
        item: &str,
        _column: &str,
        users: &[String],
    ) -> Result<(), TrackerError> {
        self.update(item, json!({ "assigneeId": users.first() }))
    }

    /// The estimate, rounded: Linear estimates are whole points.
    fn set_number(
        &self,
        _board: &str,
        item: &str,
        _column: &str,
        value: Option<f64>,
    ) -> Result<(), TrackerError> {
        self.update(item, json!({ "estimate": value.map(|v| v.round() as i64) }))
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
            json!({ "dueDate": value.map(|d| d.format("%Y-%m-%d").to_string()) }),
        )
    }

    fn set_title(&self, _board: &str, item: &str, title: &str) -> Result<(), TrackerError> {
        self.update(item, json!({ "title": title }))
    }

    fn set_description(&self, _board: &str, item: &str, text: &str) -> Result<(), TrackerError> {
        self.update(item, json!({ "description": text }))
    }

    /// Linear keeps a deleted issue in its trash for a while.
    fn delete_item(&self, _board: &str, item: &str) -> Result<(), TrackerError> {
        let data = self.query(
            "mutation ($id: String!) { issueDelete(id: $id) { success } }",
            json!({ "id": item }),
        )?;
        succeeded(&data, "issueDelete")
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// Answers requests in turn and keeps what was sent.
    #[derive(Clone, Default)]
    pub(crate) struct Script {
        pub answers: Arc<Mutex<Vec<Value>>>,
        pub sent: Arc<Mutex<Vec<Value>>>,
    }

    impl Transport for Script {
        fn post(&self, _: &str, body: &Value) -> Result<(u16, Value), String> {
            self.sent.lock().unwrap().push(body.clone());
            let mut answers = self.answers.lock().unwrap();
            Ok(if answers.is_empty() {
                (500, Value::Null)
            } else {
                (200, answers.remove(0))
            })
        }
    }

    pub(crate) fn client(answers: Vec<Value>) -> (Linear, Script) {
        let script = Script {
            answers: Arc::new(Mutex::new(answers)),
            ..Default::default()
        };
        (
            Linear::with_transport("lin_api_x".into(), Box::new(script.clone())),
            script,
        )
    }

    pub(crate) fn team_answer() -> Value {
        json!({ "data": {
            "organization": { "urlKey": "acme" },
            "team": { "id": "t1", "key": "ENG", "name": "Engineering",
                "states": { "nodes": [
                    { "id": "s-done", "name": "Done", "color": "#5e6ad2", "type": "completed", "position": 0 },
                    { "id": "s-todo", "name": "Todo", "color": "#e2e2e2", "type": "unstarted", "position": 1 },
                    { "id": "s-back", "name": "Backlog", "color": "#bec2c8", "type": "backlog", "position": 0 },
                    { "id": "s-prog", "name": "In Progress", "color": "#f2c94c", "type": "started", "position": 0 },
                    { "id": "s-rev", "name": "In Review", "color": "#0f783c", "type": "started", "position": 1 }
                ] } } } })
    }

    pub(crate) fn issue(identifier: &str, state: &str, cycle: Option<&str>) -> Value {
        json!({
            "id": format!("uuid-{identifier}"), "identifier": identifier,
            "title": format!("Issue {identifier}"),
            "url": format!("https://linear.app/acme/issue/{identifier}"),
            "updatedAt": "2026-12-10T10:00:00.000Z",
            "priority": 2, "priorityLabel": "High", "estimate": 3, "dueDate": "2026-12-20",
            "state": { "id": "s", "name": state, "color": "#f2c94c", "type": "started" },
            "assignee": { "id": "u1", "name": "zoe", "displayName": "Zoë" },
            "labels": { "nodes": [ { "name": "Bug" } ] },
            "cycle": cycle.map(|id| json!({ "id": id, "name": null, "number": 14 })),
            "project": { "id": "p1", "name": "Login" },
            "children": { "nodes": [ { "id": "c1", "identifier": "ENG-9" } ] }
        })
    }

    pub(crate) fn issues_answer(issues: Vec<Value>) -> Value {
        json!({ "data": { "issues": {
            "pageInfo": { "hasNextPage": false, "endCursor": null },
            "nodes": issues } } })
    }

    #[test]
    fn a_team_becomes_a_board_whose_columns_the_roles_find() {
        let (client, script) = client(vec![
            team_answer(),
            issues_answer(vec![issue("ENG-1", "In Progress", Some("c14"))]),
        ]);
        let snapshot = client.board("t1").unwrap();
        let schema = &snapshot.schema;
        assert_eq!(
            schema.url.as_deref(),
            Some("https://linear.app/acme/team/ENG/active")
        );
        let states: Vec<&str> = (schema.status_options("status").iter())
            .map(|o| o.label.as_str())
            .collect();
        assert_eq!(
            states,
            ["Backlog", "Todo", "In Progress", "In Review", "Done"]
        );
        assert!(schema.status_options("status")[4].done);
        let roles = crate::integrations::BoardRoles::detect(schema);
        assert_eq!(roles.status.as_deref(), Some("status"));
        assert_eq!(roles.priority.as_deref(), Some("priority"));
        assert_eq!(roles.people.as_deref(), Some("assignee"));
        assert_eq!(roles.points.as_deref(), Some("estimate"));
        assert_eq!(roles.due.as_deref(), Some("due"));
        let item = &snapshot.items[0];
        assert_eq!(
            (item.provider, item.id.as_str()),
            (Provider::Linear, "ENG-1")
        );
        assert_eq!(item.status(Some("priority")).unwrap().label, "High");
        assert_eq!(item.cell("estimate").unwrap().number(), Some(3.0));
        assert_eq!(item.cell(CYCLE_COLUMN).unwrap().ids, ["c14"]);
        assert_eq!(item.cell(CYCLE_COLUMN).unwrap().text, "Cycle 14");
        assert_eq!(item.subitem_count(), 1);
        assert_eq!(item.branch_name(), "eng-1-issue-eng-1");
        // Done issues older than the window, and canceled ones, stay out.
        let sent = script.sent.lock().unwrap();
        let filter = &sent[1]["variables"]["filter"];
        assert_eq!(filter["team"]["id"]["eq"], "t1");
        assert_eq!(filter["canceledAt"]["null"], true);
        assert!(filter["or"][1]["completedAt"]["gt"].is_string());
    }

    #[test]
    fn edits_become_issue_updates() {
        let ok = json!({ "data": { "issueUpdate": { "success": true } } });
        let states = json!({ "data": { "team": { "states": { "nodes": [
            { "id": "s-rev", "name": "In Review", "type": "started", "position": 1 } ] } } } });
        let (client, script) = client(vec![
            states,
            ok.clone(),
            ok.clone(),
            ok.clone(),
            ok.clone(),
            ok.clone(),
            ok,
        ]);
        client
            .set_status("t1", "ENG-1", "status", "in review")
            .unwrap();
        client
            .set_status("t1", "ENG-1", "priority", "Urgent")
            .unwrap();
        client.set_value("t1", "ENG-1", "priority", "").unwrap();
        client
            .set_people("t1", "ENG-1", "assignee", &["u2".into()])
            .unwrap();
        client
            .set_number("t1", "ENG-1", "estimate", Some(2.6))
            .unwrap();
        client
            .set_date("t1", "ENG-1", "due", NaiveDate::from_ymd_opt(2026, 12, 24))
            .unwrap();
        let sent = script.sent.lock().unwrap();
        let input = |i: usize| sent[i]["variables"]["input"].clone();
        assert_eq!(sent[1]["variables"]["id"], "ENG-1");
        assert_eq!(input(1), json!({ "stateId": "s-rev" }));
        assert_eq!(input(2), json!({ "priority": 1 }));
        assert_eq!(input(3), json!({ "priority": 0 }));
        assert_eq!(input(4), json!({ "assigneeId": "u2" }));
        assert_eq!(input(5), json!({ "estimate": 3 }));
        assert_eq!(input(6), json!({ "dueDate": "2026-12-24" }));
        assert!(client.set_value("t1", "ENG-1", "labels", "Bug").is_err());
    }

    #[test]
    fn comments_nest_replies_under_their_thread() {
        let list = [
            json!({ "id": "a", "body": "first", "createdAt": "2026-12-01T00:00:00Z", "user": { "name": "x" } }),
            json!({ "id": "b", "body": "second", "createdAt": "2026-12-03T00:00:00Z", "user": { "displayName": "Zoë" } }),
            json!({ "id": "r2", "body": "late reply", "createdAt": "2026-12-05T00:00:00Z", "parent": { "id": "a" } }),
            json!({ "id": "r1", "body": "reply", "createdAt": "2026-12-02T00:00:00Z", "parent": { "id": "a" } }),
        ];
        let comments = threads(&list);
        assert_eq!(comments.len(), 2);
        assert_eq!(
            (comments[0].id.as_str(), comments[0].author.as_str()),
            ("b", "Zoë")
        );
        let replies: Vec<&str> = comments[1]
            .replies
            .iter()
            .map(|r| r.body.as_str())
            .collect();
        assert_eq!(replies, ["reply", "late reply"]);
    }

    #[test]
    fn errors_say_what_went_wrong() {
        let auth = json!({ "errors": [ { "message": "Authentication required", "extensions": { "code": "AUTHENTICATION_ERROR" } } ] });
        assert_eq!(error_of(200, &auth), Some(TrackerError::Unauthorized));
        assert_eq!(
            error_of(401, &Value::Null),
            Some(TrackerError::Unauthorized)
        );
        let limited =
            json!({ "errors": [ { "message": "x", "extensions": { "code": "RATELIMITED" } } ] });
        assert!(matches!(
            error_of(400, &limited),
            Some(TrackerError::RateLimited { .. })
        ));
        let other = json!({ "errors": [ { "message": "Entity not found", "extensions": { "userPresentableMessage": "Issue not found." } } ] });
        assert_eq!(
            error_of(200, &other),
            Some(TrackerError::Api("Issue not found.".into()))
        );
        assert_eq!(error_of(200, &json!({ "data": {} })), None);
    }
}
