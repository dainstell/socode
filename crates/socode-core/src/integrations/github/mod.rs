//! GitHub Projects (the new projects, `ProjectV2`) behind [`Tracker`] and,
//! in [`sprint`], the Sprint board's [`super::sprint::SprintTracker`].
//!
//! A project is the board. Its fields are the columns: single selects are
//! status-like (Status, Priority, ...), numbers, dates and text keep their
//! kind, and an iteration field is the sprint link. An item is the
//! project's card (its id is the project item's, `PVTI_…`); the issue,
//! pull request or draft behind it gives the title, assignees and labels.
//!
//! Requests go through the GitHub CLI (`gh api graphql`) with the account
//! the project picked (`github_auth`), so SOCode never holds a GitHub
//! token. Projects need the token's `project` scope
//! (`gh auth refresh -s project`).
pub mod sprint;

use super::{
    Account, BoardSchema, BoardSnapshot, Cell, Column, Comment, Container, Group, ItemDetail,
    Offline, PeopleCell, Provider, StatusCell, StatusOption, Tracker, TrackerError, Transport,
    WorkItem,
};
use chrono::NaiveDate;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Items per request, and pages per project: a thousand items at most.
const PAGE: usize = 100;
const MAX_PAGES: usize = 10;
pub const MAX_COMMENTS: usize = 50;

/// The assignees and labels of the issue behind an item, as columns.
pub const ASSIGNEES: &str = "assignees";
pub const LABELS: &str = "labels";
/// The issue or pull request behind an item: its number as text, its node
/// id in `ids`.
pub const CONTENT: &str = "content";

const FIELD_FIELDS: &str = "... on ProjectV2FieldCommon { id name dataType } \
     ... on ProjectV2SingleSelectField { options { id name color } }";

const CONTENT_FIELDS: &str = "... on Issue { id number title url state updatedAt \
       repository { nameWithOwner } assignees(first: 10) { nodes { id login name } } \
       labels(first: 10) { nodes { name } } } \
     ... on PullRequest { id number title url state updatedAt \
       repository { nameWithOwner } assignees(first: 10) { nodes { id login name } } \
       labels(first: 10) { nodes { name } } } \
     ... on DraftIssue { id title updatedAt assignees(first: 10) { nodes { id login name } } }";

/// Each value's field, asked inside every fragment: the values are a union.
const VALUE_FIELDS: &str = "\
     ... on ProjectV2ItemFieldSingleSelectValue { optionId name color field { ... on ProjectV2FieldCommon { id } } } \
     ... on ProjectV2ItemFieldIterationValue { iterationId title field { ... on ProjectV2FieldCommon { id } } } \
     ... on ProjectV2ItemFieldNumberValue { number field { ... on ProjectV2FieldCommon { id } } } \
     ... on ProjectV2ItemFieldDateValue { date field { ... on ProjectV2FieldCommon { id } } } \
     ... on ProjectV2ItemFieldTextValue { text field { ... on ProjectV2FieldCommon { id } } }";

/// Runs `gh api graphql` in a project's folder, so its account signs in.
struct GhCli {
    root: PathBuf,
}

impl Transport for GhCli {
    fn post(&self, _token: &str, body: &Value) -> Result<(u16, Value), String> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let binary = crate::scm::shell::resolve_gui_binary("gh").ok_or_else(|| {
            "GitHub CLI (`gh`) is not installed. Install it from cli.github.com.".to_owned()
        })?;
        let mut command = Command::new(binary);
        command
            .current_dir(&self.root)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_PAGER", "cat");
        crate::scm::shell::apply_gui_env(&mut command);
        let applied = crate::github_auth::apply_gh_auth(&mut command, &self.root, None)?;
        command
            .args(["api", "graphql", "--input", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::process::configure_child(&mut command);
        let clean = |e: String| crate::github_auth::sanitize_optional_error(applied.as_ref(), e);
        let mut child = command.spawn().map_err(|e| clean(e.to_string()))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(body.to_string().as_bytes())
                .map_err(|e| clean(e.to_string()))?;
        }
        let output = child.wait_with_output().map_err(|e| clean(e.to_string()))?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        // `gh` prints the answer (errors too) and fails the exit code on errors.
        if let Ok(value) = serde_json::from_str::<Value>(stdout.trim()) {
            return Ok((if output.status.success() { 200 } else { 400 }, value));
        }
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        if stderr.contains("gh auth login") || stderr.contains("not logged") {
            return Ok((401, Value::Null));
        }
        Err(clean(if stderr.is_empty() {
            "GitHub CLI failed.".into()
        } else {
            stderr
        }))
    }
}

pub struct GitHubProjects {
    transport: Box<dyn Transport>,
}

impl GitHubProjects {
    /// A client signed in as `project`'s GitHub account (the default one
    /// without a project).
    pub fn new(project: Option<&Path>) -> Self {
        let root = project
            .map(Path::to_path_buf)
            .unwrap_or_else(std::env::temp_dir);
        Self::with_transport(Box::new(GhCli { root }))
    }

    pub fn with_transport(transport: Box<dyn Transport>) -> Self {
        Self { transport }
    }

    pub fn offline() -> Self {
        Self::with_transport(Box::new(Offline))
    }

    fn query(&self, query: &str, variables: Value) -> Result<Value, TrackerError> {
        let body = json!({ "query": query, "variables": variables });
        let (status, value) = self
            .transport
            .post("", &body)
            .map_err(TrackerError::Network)?;
        if let Some(error) = error_of(status, &value) {
            return Err(error);
        }
        Ok(value.get("data").cloned().unwrap_or(Value::Null))
    }

    /// Sets field `field` of item `item` on `project` (`value` is a
    /// `ProjectV2FieldValue`; `None` clears it).
    fn set_field(
        &self,
        project: &str,
        item: &str,
        field: &str,
        value: Option<Value>,
    ) -> Result<(), TrackerError> {
        match value {
            Some(value) => self.query(
                "mutation ($input: UpdateProjectV2ItemFieldValueInput!) { \
                   updateProjectV2ItemFieldValue(input: $input) { projectV2Item { id } } }",
                json!({ "input": { "projectId": project, "itemId": item, "fieldId": field, "value": value } }),
            ),
            None => self.query(
                "mutation ($input: ClearProjectV2ItemFieldValueInput!) { \
                   clearProjectV2ItemFieldValue(input: $input) { projectV2Item { id } } }",
                json!({ "input": { "projectId": project, "itemId": item, "fieldId": field } }),
            ),
        }
        .map(drop)
    }

    /// Adds a draft issue titled `title` to `project`; answers its item id.
    pub fn add_draft(&self, project: &str, title: &str) -> Result<String, TrackerError> {
        let data = self.query(
            "mutation ($input: AddProjectV2DraftIssueInput!) { \
               addProjectV2DraftIssue(input: $input) { projectItem { id } } }",
            json!({ "input": { "projectId": project, "title": title } }),
        )?;
        opt_text(&data, "/addProjectV2DraftIssue/projectItem/id")
            .ok_or_else(|| TrackerError::Api("GitHub did not add the draft.".into()))
    }

    /// Changes the title and/or body of the draft, issue or pull request
    /// behind `item`.
    fn edit_content(
        &self,
        item: &str,
        title: Option<&str>,
        body: Option<&str>,
    ) -> Result<(), TrackerError> {
        let content = self.content(item)?;
        let id = text(&content, "id");
        let mut input = serde_json::Map::new();
        if let Some(title) = title {
            input.insert("title".into(), json!(title));
        }
        if let Some(body) = body {
            input.insert("body".into(), json!(body));
        }
        let (mutation, kind, key) = match text(&content, "__typename").as_str() {
            "DraftIssue" => (
                "updateProjectV2DraftIssue",
                "UpdateProjectV2DraftIssueInput",
                "draftIssueId",
            ),
            "PullRequest" => (
                "updatePullRequest",
                "UpdatePullRequestInput",
                "pullRequestId",
            ),
            _ => ("updateIssue", "UpdateIssueInput", "id"),
        };
        input.insert(key.into(), json!(id));
        self.query(
            &format!(
                "mutation ($input: {kind}!) {{ {mutation}(input: $input) {{ clientMutationId }} }}"
            ),
            json!({ "input": input }),
        )
        .map(drop)
    }

    /// Sets an iteration (`None`: none) on `item`.
    pub fn set_iteration(
        &self,
        project: &str,
        item: &str,
        field: &str,
        iteration: Option<&str>,
    ) -> Result<(), TrackerError> {
        self.set_field(
            project,
            item,
            field,
            iteration.map(|id| json!({ "iterationId": id })),
        )
    }

    /// The issue, pull request or draft behind item `item`, with its
    /// type (`__typename`) and assignees.
    fn content(&self, item: &str) -> Result<Value, TrackerError> {
        let data = self.query(
            &format!(
                "query ($id: ID!) {{ node(id: $id) {{ ... on ProjectV2Item {{ id content {{ __typename {CONTENT_FIELDS} }} }} }} }}"
            ),
            json!({ "id": item }),
        )?;
        data.pointer("/node/content")
            .filter(|c| !c.is_null())
            .cloned()
            .ok_or_else(|| {
                TrackerError::Api("That item is gone, or you have no access to it.".into())
            })
    }

    fn project(&self, id: &str, after: Option<&str>) -> Result<Value, TrackerError> {
        let data = self.query(
            &format!(
                "query ($id: ID!, $first: Int!, $after: String) {{ node(id: $id) {{ ... on ProjectV2 {{ \
                   id title url fields(first: 50) {{ nodes {{ {FIELD_FIELDS} }} }} \
                   items(first: $first, after: $after) {{ pageInfo {{ hasNextPage endCursor }} \
                     nodes {{ id isArchived content {{ __typename {CONTENT_FIELDS} }} \
                       fieldValues(first: 30) {{ nodes {{ {VALUE_FIELDS} }} }} }} }} }} }} }}"
            ),
            json!({ "id": id, "first": PAGE, "after": after }),
        )?;
        data.get("node")
            .filter(|n| !n.is_null())
            .cloned()
            .ok_or_else(|| {
                TrackerError::Api("That project is gone, or you have no access to it.".into())
            })
    }
}

/// `errors`, missing scopes and statuses as [`TrackerError`]s.
fn error_of(status: u16, value: &Value) -> Option<TrackerError> {
    let errors: Vec<&Value> = (value.get("errors").and_then(Value::as_array))
        .into_iter()
        .flatten()
        .collect();
    let messages: Vec<&str> = (errors.iter())
        .filter_map(|e| e.get("message").and_then(Value::as_str))
        .collect();
    if status == 401 || messages.iter().any(|m| m.contains("Bad credentials")) {
        return Some(TrackerError::Unauthorized);
    }
    if errors
        .iter()
        .any(|e| e.get("type").and_then(Value::as_str) == Some("INSUFFICIENT_SCOPES"))
        || messages.iter().any(|m| m.contains("required scopes"))
    {
        return Some(TrackerError::Api(
            "The GitHub account has no access to projects. Run `gh auth refresh -s project` in a terminal, then refresh."
                .into(),
        ));
    }
    if errors
        .iter()
        .any(|e| e.get("type").and_then(Value::as_str) == Some("RATE_LIMITED"))
    {
        return Some(TrackerError::RateLimited { retry_in: 60 });
    }
    if let Some(message) = messages.first() {
        return Some(TrackerError::Api((*message).to_owned()));
    }
    (status >= 400 && value.get("data").is_none())
        .then(|| TrackerError::Api(format!("GitHub answered {status}.")))
}

fn nodes(value: Option<&Value>) -> Vec<Value> {
    value
        .and_then(|v| v.get("nodes"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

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

/// GitHub's option colors as hex.
fn color(name: &str) -> Option<String> {
    Some(
        match name {
            "GRAY" => "#8c959f",
            "BLUE" => "#0969da",
            "GREEN" => "#1a7f37",
            "YELLOW" => "#bf8700",
            "ORANGE" => "#bc4c00",
            "RED" => "#cf222e",
            "PINK" => "#bf3989",
            "PURPLE" => "#8250df",
            _ => return None,
        }
        .to_owned(),
    )
}

fn number_text(value: &Value) -> String {
    match value.as_f64() {
        Some(n) if n.fract() == 0.0 => format!("{}", n as i64),
        Some(n) => n.to_string(),
        None => String::new(),
    }
}

/// A project's fields as columns, and its single selects' options.
fn parse_schema(project: &Value) -> BoardSchema {
    let mut columns = vec![
        Column {
            id: ASSIGNEES.into(),
            title: "Assignees".into(),
            kind: "people".into(),
        },
        Column {
            id: LABELS.into(),
            title: "Labels".into(),
            kind: "tags".into(),
        },
    ];
    let mut statuses = Vec::new();
    let mut status_ids = Vec::new();
    for field in nodes(project.get("fields")) {
        let (id, name) = (text(&field, "id"), text(&field, "name"));
        let kind = match text(&field, "dataType").as_str() {
            "SINGLE_SELECT" => "status",
            "NUMBER" => "numbers",
            "DATE" => "date",
            "TEXT" => "text",
            "ITERATION" => "board_relation",
            // Title, assignees, labels, repository, ...: the content's own.
            _ => continue,
        };
        if kind == "status" {
            let options = field
                .get("options")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            statuses.push((
                id.clone(),
                (options.iter())
                    .map(|o| StatusOption {
                        label: text(o, "name"),
                        color: color(&text(o, "color")),
                        done: false,
                    })
                    .collect(),
            ));
            status_ids.push((
                id.clone(),
                (options.iter())
                    .map(|o| (text(o, "id"), text(o, "name")))
                    .collect(),
            ));
        }
        columns.push(Column {
            id,
            title: name,
            kind: kind.into(),
        });
    }
    // The project's own option order is the lanes'.
    let status_order = statuses.iter().map(|(id, _)| id.clone()).collect();
    BoardSchema {
        id: text(project, "id"),
        name: text(project, "title"),
        url: opt_text(project, "url"),
        columns,
        statuses,
        status_ids,
        status_order,
        ..Default::default()
    }
}

/// A project item as an item of project `board`.
fn parse_item(node: &Value, board: &str) -> WorkItem {
    let content = node.get("content").cloned().unwrap_or(Value::Null);
    let mut statuses = Vec::new();
    let mut cells = Vec::new();
    for value in nodes(node.get("fieldValues")) {
        let field = text(&value, "/field/id");
        if field.is_empty() {
            continue;
        }
        if value.get("optionId").is_some() {
            statuses.push(StatusCell {
                column: field,
                label: text(&value, "name"),
                color: color(&text(&value, "color")),
            });
        } else if value.get("iterationId").is_some() {
            cells.push(Cell {
                column: field,
                kind: "board_relation".into(),
                text: text(&value, "title"),
                ids: vec![text(&value, "iterationId")],
            });
        } else if let Some(number) = value.get("number").filter(|n| !n.is_null()) {
            cells.push(Cell {
                column: field,
                kind: "numbers".into(),
                text: number_text(number),
                ids: Vec::new(),
            });
        } else if let Some(date) = opt_text(&value, "date") {
            cells.push(Cell {
                column: field,
                kind: "date".into(),
                text: date,
                ids: Vec::new(),
            });
        } else if let Some(text) = opt_text(&value, "text") {
            cells.push(Cell {
                column: field,
                kind: "text".into(),
                text,
                ids: Vec::new(),
            });
        }
    }
    let assignees = nodes(content.get("assignees"));
    let people = (!assignees.is_empty())
        .then(|| PeopleCell {
            column: ASSIGNEES.into(),
            people: assignees.iter().map(|a| text(a, "id")).collect(),
            names: (assignees.iter())
                .map(|a| opt_text(a, "name").unwrap_or_else(|| text(a, "login")))
                .collect(),
        })
        .into_iter()
        .collect();
    let labels: Vec<String> = (nodes(content.get("labels")).iter())
        .map(|l| text(l, "name"))
        .collect();
    if !labels.is_empty() {
        cells.push(Cell {
            column: LABELS.into(),
            kind: "tags".into(),
            text: labels.join(", "),
            ids: Vec::new(),
        });
    }
    if let Some(number) = content.get("number").and_then(Value::as_i64) {
        cells.push(Cell {
            column: CONTENT.into(),
            kind: "text".into(),
            text: format!("#{number}"),
            ids: vec![text(&content, "id")],
        });
    }
    let repo = opt_text(&content, "/repository/nameWithOwner");
    WorkItem {
        provider: Provider::GitHub,
        id: text(node, "id"),
        board_id: board.to_owned(),
        title: text(&content, "title"),
        url: text(&content, "url"),
        group: repo.map(|repo| Group {
            id: repo.clone(),
            title: repo,
            color: None,
        }),
        statuses,
        people,
        updated_at: opt_text(&content, "updatedAt"),
        cells,
    }
}

impl WorkItem {
    /// The issue or pull request number behind a GitHub project item.
    pub fn issue_number(&self) -> Option<u64> {
        self.cell(CONTENT)?
            .text
            .trim_start_matches('#')
            .parse()
            .ok()
    }
}

fn parse_comment(node: &Value) -> Comment {
    Comment {
        author: opt_text(node, "/author/login").unwrap_or_else(|| "ghost".into()),
        body: text(node, "body"),
        created_at: opt_text(node, "createdAt"),
        id: text(node, "id"),
        replies: Vec::new(),
    }
}

impl Tracker for GitHubProjects {
    fn provider(&self) -> Provider {
        Provider::GitHub
    }

    fn me(&self) -> Result<Account, TrackerError> {
        // No `email`: it needs the `user:email` scope, which `gh` does not ask for.
        let data = self.query("query { viewer { id login name } }", json!({}))?;
        let viewer = data
            .get("viewer")
            .filter(|v| !v.is_null())
            .ok_or_else(|| TrackerError::Api("GitHub sent no user".into()))?;
        Ok(Account {
            id: text(viewer, "id"),
            name: opt_text(viewer, "name").unwrap_or_else(|| text(viewer, "login")),
            email: String::new(),
            team: String::new(),
            slug: text(viewer, "login"),
        })
    }

    /// The user's projects and their organizations' open ones.
    fn boards(&self) -> Result<Vec<Container>, TrackerError> {
        let data = self.query(
            "query { viewer { login projectsV2(first: 50) { nodes { id title closed } } \
               organizations(first: 25) { nodes { login projectsV2(first: 50) { nodes { id title closed } } } } } }",
            json!({}),
        )?;
        let viewer = data.get("viewer").cloned().unwrap_or(Value::Null);
        let mut boards = Vec::new();
        let mut add = |owner: String, projects: Vec<Value>| {
            for project in projects {
                if project.get("closed").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                boards.push(Container {
                    id: text(&project, "id"),
                    name: text(&project, "title"),
                    workspace: Some(owner.clone()),
                });
            }
        };
        add(text(&viewer, "login"), nodes(viewer.get("projectsV2")));
        for org in nodes(viewer.get("organizations")) {
            add(text(&org, "login"), nodes(org.get("projectsV2")));
        }
        Ok(boards)
    }

    /// The project's items, archived ones left out.
    fn board(&self, id: &str) -> Result<BoardSnapshot, TrackerError> {
        let first = self.project(id, None)?;
        let schema = parse_schema(&first);
        let mut items = Vec::new();
        let mut page = first;
        let mut truncated = false;
        for count in 0..MAX_PAGES {
            let list = page.get("items").cloned().unwrap_or(Value::Null);
            items.extend(
                nodes(Some(&list))
                    .iter()
                    .filter(|n| n.get("isArchived").and_then(Value::as_bool) != Some(true))
                    .map(|n| parse_item(n, &schema.id)),
            );
            let more = list
                .pointer("/pageInfo/hasNextPage")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !more {
                break;
            }
            if count + 1 == MAX_PAGES {
                truncated = true;
                break;
            }
            page = self.project(id, Some(&text(&list, "/pageInfo/endCursor")))?;
        }
        Ok(BoardSnapshot {
            schema,
            items,
            fetched_at: crate::time::now_ms(),
            truncated,
        })
    }

    fn item(&self, id: &str) -> Result<ItemDetail, TrackerError> {
        self.item_detail(id, 10)
    }

    fn item_detail(&self, id: &str, updates: usize) -> Result<ItemDetail, TrackerError> {
        let comments = format!(
            "body comments(last: {}) {{ nodes {{ id body createdAt author {{ login }} }} }}",
            updates.clamp(1, MAX_COMMENTS)
        );
        let data = self.query(
            &format!(
                "query ($id: ID!) {{ node(id: $id) {{ ... on ProjectV2Item {{ id project {{ id }} \
                   content {{ __typename {CONTENT_FIELDS} ... on Issue {{ {comments} }} \
                     ... on PullRequest {{ {comments} }} ... on DraftIssue {{ body }} }} \
                   fieldValues(first: 30) {{ nodes {{ {VALUE_FIELDS} }} }} }} }} }}"
            ),
            json!({ "id": id }),
        )?;
        let node = data.get("node").filter(|n| !n.is_null()).ok_or_else(|| {
            TrackerError::Api("That item is gone, or you have no access to it.".into())
        })?;
        let content = node.get("content").cloned().unwrap_or(Value::Null);
        let mut comments: Vec<Comment> = (nodes(content.get("comments")).iter())
            .map(parse_comment)
            .collect();
        comments.reverse();
        Ok(ItemDetail {
            item: parse_item(node, &text(node, "/project/id")),
            description: text(&content, "body"),
            comments,
            subitems: Vec::new(),
            files: Vec::new(),
        })
    }

    fn comment(&self, item: &str, body: &str) -> Result<(), TrackerError> {
        let content = self.content(item)?;
        if text(&content, "__typename") == "DraftIssue" {
            return Err(TrackerError::Api(
                "A draft has no comments; convert it to an issue first.".into(),
            ));
        }
        self.query(
            "mutation ($input: AddCommentInput!) { addComment(input: $input) { clientMutationId } }",
            json!({ "input": { "subjectId": text(&content, "id"), "body": body } }),
        )
        .map(drop)
    }

    /// The option named `label` of single select `column`.
    fn set_status(
        &self,
        board: &str,
        item: &str,
        column: &str,
        label: &str,
    ) -> Result<(), TrackerError> {
        let data = self.query(
            "query ($id: ID!) { node(id: $id) { ... on ProjectV2SingleSelectField { options { id name } } } }",
            json!({ "id": column }),
        )?;
        let options = data
            .pointer("/node/options")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let option = options
            .iter()
            .find(|o| text(o, "name").eq_ignore_ascii_case(label))
            .ok_or_else(|| TrackerError::Api(format!("The field has no \"{label}\" option.")))?;
        self.set_field(
            board,
            item,
            column,
            Some(json!({ "singleSelectOptionId": text(option, "id") })),
        )
    }

    /// A text field's text, or a single select's option by name; empty
    /// clears the field.
    fn set_value(
        &self,
        board: &str,
        item: &str,
        column: &str,
        value: &str,
    ) -> Result<(), TrackerError> {
        if value.trim().is_empty() {
            return self.set_field(board, item, column, None);
        }
        if column.starts_with("PVTSSF") {
            return self.set_status(board, item, column, value);
        }
        self.set_field(board, item, column, Some(json!({ "text": value })))
    }

    /// The assignees of the issue, pull request or draft behind `item`.
    fn set_people(
        &self,
        _board: &str,
        item: &str,
        _column: &str,
        users: &[String],
    ) -> Result<(), TrackerError> {
        let content = self.content(item)?;
        let id = text(&content, "id");
        if text(&content, "__typename") == "DraftIssue" {
            return self
                .query(
                    "mutation ($input: UpdateProjectV2DraftIssueInput!) { \
                       updateProjectV2DraftIssue(input: $input) { draftIssue { id } } }",
                    json!({ "input": { "draftIssueId": id, "assigneeIds": users } }),
                )
                .map(drop);
        }
        let current: Vec<String> = (nodes(content.get("assignees")).iter())
            .map(|a| text(a, "id"))
            .collect();
        let gone: Vec<&String> = current.iter().filter(|c| !users.contains(c)).collect();
        let new: Vec<&String> = users.iter().filter(|u| !current.contains(u)).collect();
        if !gone.is_empty() {
            self.query(
                "mutation ($input: RemoveAssigneesFromAssignableInput!) { \
                   removeAssigneesFromAssignable(input: $input) { clientMutationId } }",
                json!({ "input": { "assignableId": id, "assigneeIds": gone } }),
            )?;
        }
        if !new.is_empty() {
            self.query(
                "mutation ($input: AddAssigneesToAssignableInput!) { \
                   addAssigneesToAssignable(input: $input) { clientMutationId } }",
                json!({ "input": { "assignableId": id, "assigneeIds": new } }),
            )?;
        }
        Ok(())
    }

    fn set_number(
        &self,
        board: &str,
        item: &str,
        column: &str,
        value: Option<f64>,
    ) -> Result<(), TrackerError> {
        self.set_field(board, item, column, value.map(|n| json!({ "number": n })))
    }

    fn set_date(
        &self,
        board: &str,
        item: &str,
        column: &str,
        value: Option<NaiveDate>,
    ) -> Result<(), TrackerError> {
        self.set_field(
            board,
            item,
            column,
            value.map(|d| json!({ "date": d.format("%Y-%m-%d").to_string() })),
        )
    }

    fn set_title(&self, _board: &str, item: &str, title: &str) -> Result<(), TrackerError> {
        self.edit_content(item, Some(title), None)
    }

    fn set_description(&self, _board: &str, item: &str, text: &str) -> Result<(), TrackerError> {
        self.edit_content(item, None, Some(text))
    }

    /// Takes the item off the project: a draft goes, an issue or pull
    /// request stays in its repository.
    fn delete_item(&self, board: &str, item: &str) -> Result<(), TrackerError> {
        self.query(
            "mutation ($input: DeleteProjectV2ItemInput!) { deleteProjectV2Item(input: $input) { deletedItemId } }",
            json!({ "input": { "projectId": board, "itemId": item } }),
        )
        .map(drop)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::integrations::linear::tests::Script;
    use std::sync::{Arc, Mutex};

    pub(crate) fn client(answers: Vec<Value>) -> (GitHubProjects, Script) {
        let script = Script {
            answers: Arc::new(Mutex::new(answers)),
            ..Default::default()
        };
        (
            GitHubProjects::with_transport(Box::new(script.clone())),
            script,
        )
    }

    pub(crate) fn item(id: &str, number: i64, status: &str, iteration: Option<&str>) -> Value {
        let mut values = vec![
            json!({ "field": { "id": "PVTSSF_status" }, "optionId": "o", "name": status, "color": "GREEN" }),
            json!({ "field": { "id": "PVTF_points" }, "number": 3.0 }),
            json!({ "field": { "id": "PVTF_title" }, "text": format!("Issue {number}") }),
        ];
        if let Some(iteration) = iteration {
            values.push(json!({ "field": { "id": "PVTIF_sprint" }, "iterationId": iteration, "title": "Sprint 14" }));
        }
        json!({
            "id": id, "isArchived": false,
            "content": { "__typename": "Issue", "id": format!("I_{number}"), "number": number,
                "title": format!("Issue {number}"), "url": format!("https://github.com/acme/app/issues/{number}"),
                "state": "OPEN", "updatedAt": "2026-12-10T10:00:00Z",
                "repository": { "nameWithOwner": "acme/app" },
                "assignees": { "nodes": [ { "id": "U_1", "login": "zoe", "name": "Zoë" } ] },
                "labels": { "nodes": [ { "name": "bug" } ] } },
            "fieldValues": { "nodes": values }
        })
    }

    pub(crate) fn project_answer(items: Vec<Value>) -> Value {
        json!({ "data": { "node": {
            "id": "PVT_1", "title": "Roadmap", "url": "https://github.com/orgs/acme/projects/1",
            "fields": { "nodes": [
                { "id": "PVTF_title", "name": "Title", "dataType": "TITLE" },
                { "id": "PVTSSF_status", "name": "Status", "dataType": "SINGLE_SELECT",
                  "options": [ { "id": "o1", "name": "Todo", "color": "GRAY" },
                               { "id": "o2", "name": "In Progress", "color": "YELLOW" },
                               { "id": "o3", "name": "Done", "color": "GREEN" } ] },
                { "id": "PVTSSF_priority", "name": "Priority", "dataType": "SINGLE_SELECT",
                  "options": [ { "id": "p1", "name": "P0", "color": "RED" } ] },
                { "id": "PVTF_points", "name": "Estimate", "dataType": "NUMBER" },
                { "id": "PVTIF_sprint", "name": "Sprint", "dataType": "ITERATION" }
            ] },
            "items": { "pageInfo": { "hasNextPage": false, "endCursor": null }, "nodes": items }
        } } })
    }

    #[test]
    fn a_project_becomes_a_board_whose_fields_the_roles_find() {
        let (client, _) = client(vec![project_answer(vec![
            item("PVTI_1", 12, "In Progress", Some("it14")),
            json!({ "id": "PVTI_x", "isArchived": true, "content": null, "fieldValues": { "nodes": [] } }),
        ])]);
        let snapshot = client.board("PVT_1").unwrap();
        let schema = &snapshot.schema;
        let roles = crate::integrations::BoardRoles::detect(schema);
        assert_eq!(roles.status.as_deref(), Some("PVTSSF_status"));
        assert_eq!(roles.priority.as_deref(), Some("PVTSSF_priority"));
        assert_eq!(roles.points.as_deref(), Some("PVTF_points"));
        assert_eq!(roles.sprint.as_deref(), Some("PVTIF_sprint"));
        assert_eq!(roles.people.as_deref(), Some(ASSIGNEES));
        let lanes: Vec<&str> = (schema.status_options("PVTSSF_status").iter())
            .map(|o| o.label.as_str())
            .collect();
        assert_eq!(lanes, ["Todo", "In Progress", "Done"]);
        assert_eq!(snapshot.items.len(), 1, "archived items stay out");
        let item = &snapshot.items[0];
        assert_eq!(
            item.status(Some("PVTSSF_status")).unwrap().label,
            "In Progress"
        );
        assert_eq!(item.cell("PVTIF_sprint").unwrap().ids, ["it14"]);
        assert_eq!(item.issue_number(), Some(12));
        assert_eq!(item.people[0].names, ["Zoë"]);
        assert_eq!(item.group.as_ref().unwrap().title, "acme/app");
        assert_eq!(item.branch_name(), "12-issue-12");
    }

    #[test]
    fn edits_become_field_values_and_assignee_changes() {
        let ok = json!({ "data": {} });
        let options =
            json!({ "data": { "node": { "options": [ { "id": "o3", "name": "Done" } ] } } });
        let content = json!({ "data": { "node": { "content": { "__typename": "Issue", "id": "I_12",
            "assignees": { "nodes": [ { "id": "U_1" } ] } } } } });
        let (client, script) = client(vec![
            options,
            ok.clone(),
            ok.clone(),
            ok.clone(),
            content,
            ok.clone(),
            ok,
        ]);
        client
            .set_status("PVT_1", "PVTI_1", "PVTSSF_status", "done")
            .unwrap();
        client
            .set_number("PVT_1", "PVTI_1", "PVTF_points", Some(5.0))
            .unwrap();
        client
            .set_value("PVT_1", "PVTI_1", "PVTF_notes", "")
            .unwrap();
        client
            .set_people("PVT_1", "PVTI_1", ASSIGNEES, &["U_2".into()])
            .unwrap();
        let sent = script.sent.lock().unwrap();
        let input = |i: usize| sent[i]["variables"]["input"].clone();
        assert_eq!(input(1)["value"], json!({ "singleSelectOptionId": "o3" }));
        assert_eq!(input(2)["value"], json!({ "number": 5.0 }));
        assert!(sent[3]["query"]
            .as_str()
            .unwrap()
            .contains("clearProjectV2ItemFieldValue"));
        assert_eq!(
            input(5),
            json!({ "assignableId": "I_12", "assigneeIds": ["U_1"] })
        );
        assert_eq!(
            input(6),
            json!({ "assignableId": "I_12", "assigneeIds": ["U_2"] })
        );
    }

    #[test]
    fn missing_scopes_say_how_to_grant_them() {
        let scopes = json!({ "errors": [ { "type": "INSUFFICIENT_SCOPES",
            "message": "Your token has not been granted the required scopes to execute this query." } ] });
        match error_of(400, &scopes) {
            Some(TrackerError::Api(message)) => {
                assert!(message.contains("gh auth refresh -s project"))
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            error_of(401, &Value::Null),
            Some(TrackerError::Unauthorized)
        );
        assert_eq!(error_of(200, &json!({ "data": {} })), None);
    }

    /// Every query and mutation against a real project
    /// (`SOCODE_LIVE_GITHUB_PROJECT`, a `PVT_…` id), through the GitHub CLI:
    /// `cargo test -p socode-core live_github -- --ignored --nocapture`.
    /// Mutations go to made-up ids, so GitHub checks them and writes nothing.
    #[test]
    #[ignore]
    fn live_github_queries_are_valid() {
        let project = std::env::var("SOCODE_LIVE_GITHUB_PROJECT").expect("a PVT_ id");
        let client = GitHubProjects::new(None);
        let me = client.me().unwrap();
        println!("me: {}", me.slug);
        let boards = client.boards().unwrap();
        assert!(boards.iter().any(|b| b.id == project), "{boards:?}");
        let snapshot = client.board(&project).unwrap();
        println!(
            "board: {} columns, {} items",
            snapshot.schema.columns.len(),
            snapshot.items.len()
        );
        let dir = tempfile::tempdir().unwrap();
        let cache = crate::integrations::Cache::new(dir.path(), Provider::GitHub);
        let binding = crate::integrations::TrackerBinding {
            board: project.clone(),
            ..Default::default()
        };
        let today = chrono::Local::now().date_naive();
        let view = crate::integrations::sprint::load(&client, &cache, &binding, None, true, today)
            .unwrap()
            .unwrap();
        println!("source: {:?}", view.source);
        let sprints = view.sprints;
        println!(
            "sprints: {:?}",
            sprints.iter().map(|s| &s.name).collect::<Vec<_>>()
        );
        if let Some(item) = snapshot.items.first() {
            let detail = client.item_detail(&item.id, 5).unwrap();
            println!(
                "item: {} ({} comments)",
                detail.item.title,
                detail.comments.len()
            );
        }
        // Schema errors say so; a made-up id only says it resolves to nothing.
        let schema_error = |result: Result<(), TrackerError>| match result {
            Err(TrackerError::Api(message))
                if [
                    "Field '",
                    "Selections",
                    "doesn't",
                    "Argument",
                    "Variable",
                    "Expected type",
                    "not defined",
                ]
                .iter()
                .any(|needle| message.contains(needle)) =>
            {
                panic!("invalid query: {message}")
            }
            other => println!("  ok ({other:?})"),
        };
        let fake = "PVTI_lADOAAAAAA4AAAAAzgAAAAA";
        schema_error(client.set_iteration(&project, fake, "PVTIF_x", Some("x")));
        schema_error(client.set_iteration(&project, fake, "PVTIF_x", None));
        schema_error(client.set_status(&project, fake, "PVTSSF_x", "Done"));
        schema_error(client.set_people(&project, fake, ASSIGNEES, &["U_x".into()]));
        schema_error(client.comment(fake, "x"));
        schema_error(client.set_number(&project, fake, "PVTF_x", Some(1.0)));
        schema_error(client.set_date(&project, fake, "PVTF_x", None));
        schema_error(client.item_detail(fake, 5).map(drop));
        schema_error(client.add_draft("PVT_kwDOAAAAAA4AAAAA", "x").map(drop));
        schema_error(client.delete_item("PVT_kwDOAAAAAA4AAAAA", fake));
        // Each kind of content's edit, with a made-up id.
        for (mutation, kind, key) in [
            (
                "updateProjectV2DraftIssue",
                "UpdateProjectV2DraftIssueInput",
                "draftIssueId",
            ),
            ("updateIssue", "UpdateIssueInput", "id"),
            (
                "updatePullRequest",
                "UpdatePullRequestInput",
                "pullRequestId",
            ),
        ] {
            schema_error(
                client
                    .query(
                        &format!("mutation ($input: {kind}!) {{ {mutation}(input: $input) {{ clientMutationId }} }}"),
                        json!({ "input": { key: "DI_lADOAAAAAA4AAAAA", "title": "x", "body": "y" } }),
                    )
                    .map(drop),
            );
        }
        schema_error(client.updates(fake, 5).map(drop));
    }
}
