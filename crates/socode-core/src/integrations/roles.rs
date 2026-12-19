//! What a board's columns mean to the Sprint board: which one is the status,
//! the priority, the story points, the sprint link, ... Found by column type
//! and English title (case and accents ignored); titles in other languages
//! are mapped with the project binding's per-board overrides
//! ([`super::TrackerBinding::roles`]).
use super::{BoardSchema, Column};
use serde::{Deserialize, Serialize};

/// A meaning a column can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    Status,
    Priority,
    People,
    Points,
    Due,
    Start,
    /// A `board_relation` linking a task to its sprint item (monday dev).
    Sprint,
    Type,
    Epic,
    Description,
    Module,
    /// A sprint item's dates (Sprints board).
    Timeline,
    /// A sprint item's "active" checkbox or status (Sprints board).
    Active,
    /// A sprint item's "completed" checkbox (Sprints board).
    Completed,
    /// A sprint item's goal (Sprints board).
    Goal,
}

impl Role {
    pub const ALL: [Role; 15] = [
        Role::Status,
        Role::Priority,
        Role::People,
        Role::Points,
        Role::Due,
        Role::Start,
        Role::Sprint,
        Role::Type,
        Role::Epic,
        Role::Description,
        Role::Module,
        Role::Timeline,
        Role::Active,
        Role::Completed,
        Role::Goal,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Role::Status => "Status",
            Role::Priority => "Priority",
            Role::People => "People",
            Role::Points => "Points",
            Role::Due => "Due date",
            Role::Start => "Start date",
            Role::Sprint => "Sprint",
            Role::Type => "Type",
            Role::Epic => "Epic",
            Role::Description => "Description",
            Role::Module => "Module",
            Role::Timeline => "Sprint dates",
            Role::Active => "Active sprint",
            Role::Completed => "Completed sprint",
            Role::Goal => "Sprint goal",
        }
    }

    /// The column types a column of this role may have (for pickers).
    pub fn kinds(self) -> &'static [&'static str] {
        match self {
            Role::Status => &["status"],
            Role::Priority => &["status", "dropdown"],
            Role::People => &["people"],
            Role::Points => &["numbers"],
            Role::Due | Role::Start => &["date"],
            Role::Sprint => &["board_relation"],
            Role::Type | Role::Module => &["dropdown", "status", "tags", "text"],
            Role::Epic => &["dropdown", "board_relation", "status", "text"],
            Role::Description => &["long_text", "text"],
            Role::Timeline => &["timeline", "date"],
            Role::Active | Role::Completed => &["checkbox", "status"],
            Role::Goal => &["long_text", "text"],
        }
    }

    /// Title keywords, best first. A keyword matches whole words of the
    /// folded title (`story points` matches "Story Points (SP)").
    fn keywords(self) -> &'static [&'static str] {
        match self {
            Role::Status => &["status", "state", "stage"],
            Role::Priority => &["priority", "prio", "importance", "severity"],
            Role::People => &[
                "assignee",
                "assignees",
                "assigned to",
                "owner",
                "owners",
                "developer",
                "person",
                "people",
            ],
            Role::Points => &[
                "story points",
                "sprint points",
                "points",
                "point",
                "sp",
                "story point",
                "estimation",
                "estimate",
                "effort",
            ],
            Role::Due => &["due date", "due", "deadline", "end date", "end"],
            Role::Start => &["start date", "start"],
            Role::Sprint => &["sprint", "sprints", "current sprint"],
            Role::Type => &[
                "type",
                "task type",
                "issue type",
                "item type",
                "kind",
                "category",
            ],
            Role::Epic => &["epic", "epics"],
            Role::Description => &["description", "details", "notes"],
            Role::Module => &["product module", "module", "component", "area"],
            Role::Timeline => &["timeline", "sprint timeline", "dates"],
            Role::Active => &["activation", "active", "current"],
            Role::Completed => &["completed", "complete", "completion", "done"],
            Role::Goal => &["goal", "goals", "sprint goal"],
        }
    }

    /// Words that rule a title out despite a keyword ("Time Estimate (h)" is
    /// not points; "Sprint-Ready card" is not the sprint link).
    fn excluded(self) -> &'static [&'static str] {
        match self {
            Role::Points => &["h", "hour", "hours", "time", "spent"],
            Role::Sprint => &["ready", "backlog", "card"],
            _ => &[],
        }
    }

    /// The fallback when no title matches: the first column of this type.
    fn fallback_kind(self) -> Option<&'static str> {
        match self {
            Role::People => Some("people"),
            Role::Timeline => Some("timeline"),
            Role::Description => Some("long_text"),
            _ => None,
        }
    }
}

/// Column id per role. Detected with [`BoardRoles::detect`]; the same type
/// holds a binding's overrides, where `Some("")` means "no column".
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BoardRoles {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub people: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub points: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sprint: Option<String>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub epic: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeline: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
}

impl BoardRoles {
    pub fn is_empty(&self) -> bool {
        Role::ALL.iter().all(|role| self.slot(*role).is_none())
    }

    fn slot(&self, role: Role) -> &Option<String> {
        match role {
            Role::Status => &self.status,
            Role::Priority => &self.priority,
            Role::People => &self.people,
            Role::Points => &self.points,
            Role::Due => &self.due,
            Role::Start => &self.start,
            Role::Sprint => &self.sprint,
            Role::Type => &self.kind,
            Role::Epic => &self.epic,
            Role::Description => &self.description,
            Role::Module => &self.module,
            Role::Timeline => &self.timeline,
            Role::Active => &self.active,
            Role::Completed => &self.completed,
            Role::Goal => &self.goal,
        }
    }

    fn slot_mut(&mut self, role: Role) -> &mut Option<String> {
        match role {
            Role::Status => &mut self.status,
            Role::Priority => &mut self.priority,
            Role::People => &mut self.people,
            Role::Points => &mut self.points,
            Role::Due => &mut self.due,
            Role::Start => &mut self.start,
            Role::Sprint => &mut self.sprint,
            Role::Type => &mut self.kind,
            Role::Epic => &mut self.epic,
            Role::Description => &mut self.description,
            Role::Module => &mut self.module,
            Role::Timeline => &mut self.timeline,
            Role::Active => &mut self.active,
            Role::Completed => &mut self.completed,
            Role::Goal => &mut self.goal,
        }
    }

    /// The column id of `role`, if any.
    pub fn get(&self, role: Role) -> Option<&str> {
        self.slot(role).as_deref().filter(|c| !c.is_empty())
    }

    /// Sets (or with `None`, unsets) `role`. In overrides, `Some("")` keeps
    /// a detected column from being used.
    pub fn set(&mut self, role: Role, column: Option<String>) {
        *self.slot_mut(role) = column;
    }

    /// The role `column` plays, if any.
    pub fn role_of(&self, column: &str) -> Option<Role> {
        Role::ALL
            .into_iter()
            .find(|role| self.get(*role) == Some(column))
    }

    /// Each role's column, by type and title. Every column plays one role at most.
    pub fn detect(schema: &BoardSchema) -> Self {
        let mut roles = BoardRoles::default();
        let mut taken: Vec<&str> = Vec::new();
        // Specific roles first, so "Priority" (a status column) is not taken
        // for the status, and "Sprint Points" not for the sprint.
        let order = [
            Role::Priority,
            Role::Points,
            Role::Sprint,
            Role::Active,
            Role::Completed,
            Role::Status,
            Role::People,
            Role::Due,
            Role::Start,
            Role::Timeline,
            Role::Type,
            Role::Epic,
            Role::Module,
            Role::Goal,
            Role::Description,
        ];
        for role in order {
            if let Some(column) = find(schema, role, &taken) {
                taken.push(&column.id);
                roles.set(role, Some(column.id.clone()));
            }
        }
        // A board with one status column and no title match: that is the status.
        if roles.status.is_none() {
            if let Some(column) = schema
                .columns_of("status")
                .find(|c| !taken.contains(&c.id.as_str()))
            {
                roles.status = Some(column.id.clone());
            }
        }
        roles
    }

    /// These roles with `overrides` on top: a set override wins, `Some("")`
    /// clears the role.
    pub fn with_overrides(mut self, overrides: &BoardRoles) -> Self {
        for role in Role::ALL {
            if let Some(column) = overrides.slot(role) {
                self.set(role, Some(column.clone()));
            }
        }
        self
    }
}

/// A title lowercased, Turkish letters folded to ASCII, split into words.
pub(crate) fn words(title: &str) -> Vec<String> {
    let mut folded = String::new();
    for ch in title.to_lowercase().chars() {
        if ch == '\u{307}' {
            continue;
        }
        let ch = super::fold_to_ascii(ch).unwrap_or(ch);
        folded.push(if ch.is_alphanumeric() { ch } else { ' ' });
    }
    folded.split_whitespace().map(str::to_owned).collect()
}

/// Whether the words `phrase` appear in `words`, in order and adjacent.
fn has_phrase(words: &[String], phrase: &str) -> bool {
    let wanted: Vec<&str> = phrase.split(' ').collect();
    words
        .windows(wanted.len())
        .any(|window| window.iter().zip(&wanted).all(|(a, b)| a == b))
}

fn find<'a>(schema: &'a BoardSchema, role: Role, taken: &[&str]) -> Option<&'a Column> {
    let kinds = role.kinds();
    let candidates: Vec<(&Column, Vec<String>)> = schema
        .columns
        .iter()
        .filter(|c| kinds.contains(&c.kind.as_str()) && !taken.contains(&c.id.as_str()))
        .map(|c| (c, words(&c.title)))
        .filter(|(_, w)| !role.excluded().iter().any(|x| w.iter().any(|y| y == x)))
        .collect();
    for keyword in role.keywords() {
        // Prefer the role's first kind ("Priority" status over a dropdown).
        for kind in kinds {
            if let Some((column, _)) = candidates
                .iter()
                .find(|(c, w)| c.kind == *kind && has_phrase(w, keyword))
            {
                return Some(column);
            }
        }
    }
    let kind = role.fallback_kind()?;
    candidates
        .into_iter()
        .find(|(c, _)| c.kind == kind)
        .map(|(c, _)| c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema(columns: &[(&str, &str, &str)]) -> BoardSchema {
        BoardSchema {
            id: "1".into(),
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

    #[test]
    fn a_sprint_per_board_schema_maps_every_role() {
        // The columns of a real "Sprint 14 (16/11 - 30/11)" board.
        let roles = BoardRoles::detect(&schema(&[
            ("name", "Name", "name"),
            ("status", "Status", "status"),
            ("assignee", "Assignee", "people"),
            ("priority", "Priority", "status"),
            ("start_date", "Start date", "date"),
            ("due_date", "Due date", "date"),
            ("tags_text", "Tags", "text"),
            ("description", "Description", "long_text"),
            ("cf_1", "Product Module", "dropdown"),
            ("cf_2", "Type", "dropdown"),
            ("cf_3", "Epic", "dropdown"),
            ("subtasks", "Subitems", "subtasks"),
            ("n_est", "Time Estimate (h)", "numbers"),
            ("n_sp", "Sprint Points", "numbers"),
            ("rel_ready", "Sprint-Ready card", "board_relation"),
            ("rel_any", "Connect boards", "board_relation"),
        ]));
        assert_eq!(roles.get(Role::Status), Some("status"));
        assert_eq!(roles.get(Role::Priority), Some("priority"));
        assert_eq!(roles.get(Role::People), Some("assignee"));
        assert_eq!(roles.get(Role::Points), Some("n_sp"));
        assert_eq!(roles.get(Role::Start), Some("start_date"));
        assert_eq!(roles.get(Role::Due), Some("due_date"));
        assert_eq!(roles.get(Role::Description), Some("description"));
        assert_eq!(roles.get(Role::Module), Some("cf_1"));
        assert_eq!(roles.get(Role::Type), Some("cf_2"));
        assert_eq!(roles.get(Role::Epic), Some("cf_3"));
        assert_eq!(
            roles.get(Role::Sprint),
            None,
            "the backlog link is no sprint"
        );
        assert_eq!(roles.role_of("n_sp"), Some(Role::Points));
    }

    #[test]
    fn monday_dev_boards_find_the_sprint_link_and_sprint_columns() {
        let tasks = BoardRoles::detect(&schema(&[
            ("task_status", "Status", "status"),
            ("task_owner", "Owner", "people"),
            ("task_sprint", "Sprint", "board_relation"),
            ("task_epic", "Epic", "board_relation"),
            ("task_estimation", "Estimation", "numbers"),
        ]));
        assert_eq!(tasks.get(Role::Sprint), Some("task_sprint"));
        assert_eq!(tasks.get(Role::Epic), Some("task_epic"));
        assert_eq!(tasks.get(Role::Points), Some("task_estimation"));
        let sprints = BoardRoles::detect(&schema(&[
            ("sprint_timeline", "Sprint timeline", "timeline"),
            ("sprint_activation", "Sprint activation", "checkbox"),
            ("sprint_completed", "Sprint completed", "checkbox"),
            ("sprint_goals", "Sprint goals", "long_text"),
        ]));
        assert_eq!(sprints.get(Role::Timeline), Some("sprint_timeline"));
        assert_eq!(sprints.get(Role::Active), Some("sprint_activation"));
        assert_eq!(sprints.get(Role::Completed), Some("sprint_completed"));
        assert_eq!(sprints.get(Role::Goal), Some("sprint_goals"));
    }

    #[test]
    fn a_lone_status_column_is_the_status_and_overrides_win() {
        let detected = BoardRoles::detect(&schema(&[
            ("s", "Stage", "status"),
            ("n", "Size", "numbers"),
        ]));
        assert_eq!(detected.get(Role::Status), Some("s"));
        assert_eq!(detected.get(Role::Points), None);
        let overrides = BoardRoles {
            points: Some("n".into()),
            status: Some(String::new()),
            ..Default::default()
        };
        let roles = detected.with_overrides(&overrides);
        assert_eq!(roles.get(Role::Points), Some("n"));
        assert_eq!(roles.get(Role::Status), None);
        let json = serde_json::to_string(&overrides).unwrap();
        assert_eq!(json, r#"{"status":"","points":"n"}"#);
        assert!(BoardRoles::default().is_empty());
    }
}
