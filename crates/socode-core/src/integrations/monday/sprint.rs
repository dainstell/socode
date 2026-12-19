//! How monday.com keeps sprints, in one of two shapes ([`SprintSource`]):
//! monday dev's Sprints and Tasks boards, or one board per sprint named
//! like `Sprint 14 (16/11 - 30/11)`. Both become [`Sprint`]s for the
//! provider-neutral Sprint board ([`SprintTracker`]).
use super::Monday;
use crate::integrations::{
    roles::words,
    sprint::{
        board_list, board_schema, board_snapshot, sort_sprints, Sprint, SprintSource, SprintState,
        SprintTracker,
    },
    BoardRoles, BoardSchema, BoardSnapshot, Cache, Container, Group, Role, TrackerBinding,
    TrackerError,
};
use chrono::{Datelike, NaiveDate};
use std::sync::LazyLock;
/// A sprint name's number and dates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SprintName {
    pub number: Option<u32>,
    pub start: NaiveDate,
    pub end: NaiveDate,
}

/// Reads `Sprint 14 (16/11 - 30/11)`: dates `d/m` (or `d.m`), an optional
/// year (`16/11/2026`, `16/11/26`), `-`, `–` or `—` between. Without a year,
/// the year is the one that puts the range closest to `today`; a range whose
/// end comes before its start crosses into the next year.
pub fn parse_sprint_name(name: &str, today: NaiveDate) -> Option<SprintName> {
    static SPRINT: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?i)\bsprint\b(?:\s*#?\s*(\d+)\b)?").unwrap());
    static RANGE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"(\d{1,2})[./](\d{1,2})(?:[./](\d{4}|\d{2}))?\s*[-–—]\s*(\d{1,2})[./](\d{1,2})(?:[./](\d{4}|\d{2}))?",
        )
        .unwrap()
    });
    let sprint = SPRINT.captures(name)?;
    let number = sprint.get(1).and_then(|m| m.as_str().parse().ok());
    let range = RANGE.captures(name)?;
    let num = |i: usize| range.get(i).and_then(|m| m.as_str().parse::<u32>().ok());
    let year = |i: usize| {
        range.get(i).and_then(|m| {
            let y: i32 = m.as_str().parse().ok()?;
            Some(if m.as_str().len() == 2 { 2000 + y } else { y })
        })
    };
    let (sd, sm, ed, em) = (num(1)?, num(2)?, num(4)?, num(5)?);
    let crosses = (em, ed) < (sm, sd);
    let at = |start_year: i32, end_year: i32| -> Option<(NaiveDate, NaiveDate)> {
        let start = NaiveDate::from_ymd_opt(start_year, sm, sd)?;
        let end = NaiveDate::from_ymd_opt(end_year, em, ed)?;
        (start <= end).then_some((start, end))
    };
    let (start, end) = match (year(3), year(6)) {
        (Some(sy), Some(ey)) => at(sy, ey)?,
        (Some(sy), None) => at(sy, sy + i32::from(crosses))?,
        (None, Some(ey)) => at(ey - i32::from(crosses), ey)?,
        (None, None) => {
            let y = today.year();
            [y, y - 1, y + 1]
                .into_iter()
                .filter_map(|sy| at(sy, sy + i32::from(crosses)))
                .min_by_key(|(start, end)| distance(*start, *end, today))?
        }
    };
    Some(SprintName { number, start, end })
}

/// Days from `today` to the range; 0 inside it.
fn distance(start: NaiveDate, end: NaiveDate, today: NaiveDate) -> i64 {
    if today < start {
        (start - today).num_days()
    } else if today > end {
        (today - end).num_days()
    } else {
        0
    }
}

/// A sprint for a board named like a sprint.
pub fn sprint_of_board(board: &Container, today: NaiveDate) -> Option<Sprint> {
    let parsed = parse_sprint_name(&board.name, today)?;
    Some(Sprint {
        id: board.id.clone(),
        name: board.name.clone(),
        board_id: board.id.clone(),
        number: parsed.number,
        start: Some(parsed.start),
        end: Some(parsed.end),
        state: SprintState::from_dates(Some(parsed.start), Some(parsed.end), today),
        goal: None,
    })
}

/// Sprints of a one-board-per-sprint team: `boards` when given, else every
/// board named like a sprint (in `workspace` when set). Oldest first.
pub fn per_board_sprints(
    all: &[Container],
    boards: &[String],
    workspace: Option<&str>,
    today: NaiveDate,
) -> Vec<Sprint> {
    let mut sprints: Vec<Sprint> = if boards.is_empty() {
        all.iter()
            .filter(|b| workspace.is_none_or(|w| b.workspace.as_deref() == Some(w)))
            .filter_map(|b| sprint_of_board(b, today))
            .collect()
    } else {
        boards
            .iter()
            .map(|id| {
                let board = all.iter().find(|b| &b.id == id);
                let name = board.map(|b| b.name.clone()).unwrap_or_else(|| id.clone());
                board
                    .and_then(|b| sprint_of_board(b, today))
                    .unwrap_or(Sprint {
                        id: id.clone(),
                        name,
                        board_id: id.clone(),
                        number: None,
                        start: None,
                        end: None,
                        state: SprintState::Planned,
                        goal: None,
                    })
            })
            .collect()
    };
    sort_sprints(&mut sprints);
    sprints
}

/// Sprints of monday dev's Sprints board: one per item. Dates come from the
/// timeline (or start/due dates, or the name), the state from the
/// completed and active columns, else the dates.
pub fn dev_sprints(snapshot: &BoardSnapshot, roles: &BoardRoles, today: NaiveDate) -> Vec<Sprint> {
    let mut sprints: Vec<Sprint> = snapshot
        .items
        .iter()
        .map(|item| {
            let cell = |role: Role| roles.get(role).and_then(|c| item.cell(c));
            let (mut start, mut end) = match cell(Role::Timeline).and_then(|c| c.range()) {
                Some((from, to)) => (Some(from), Some(to)),
                None => (
                    cell(Role::Start).and_then(|c| c.date()),
                    cell(Role::Due).and_then(|c| c.date()),
                ),
            };
            let parsed = parse_sprint_name(&item.title, today);
            if start.is_none() && end.is_none() {
                start = parsed.map(|p| p.start);
                end = parsed.map(|p| p.end);
            }
            let flag = |role: Role, words_like: &[&str]| {
                let Some(column) = roles.get(role) else {
                    return false;
                };
                if let Some(cell) = item.cell(column) {
                    return cell.checked();
                }
                item.status(Some(column)).is_some_and(|s| {
                    let label = words(&s.label);
                    words_like.iter().any(|w| label.iter().any(|l| l == w))
                })
            };
            let state = if flag(
                Role::Completed,
                &["done", "completed", "complete", "closed"],
            ) {
                SprintState::Completed
            } else if flag(Role::Active, &["active", "current", "running"]) {
                SprintState::Active
            } else {
                SprintState::from_dates(start, end, today)
            };
            Sprint {
                id: item.id.clone(),
                name: item.title.clone(),
                board_id: snapshot.schema.id.clone(),
                number: parsed
                    .and_then(|p| p.number)
                    .or_else(|| words(&item.title).iter().find_map(|w| w.parse().ok())),
                start,
                end,
                state,
                goal: cell(Role::Goal)
                    .map(|c| c.text.clone())
                    .filter(|t| !t.is_empty()),
            }
        })
        .collect();
    sort_sprints(&mut sprints);
    sprints
}

/// A board that holds cards waiting for a sprint: `Sprint-Ready`, `Backlog`, ...
pub fn looks_like_backlog(name: &str) -> bool {
    let w = words(name);
    let has = |x: &str| w.iter().any(|y| y == x);
    has("backlog") || (has("sprint") && has("ready")) || has("ready")
}

/// Finds how a team keeps sprints from the board list and the schemas at
/// hand. `bound` (the project's board) decides when both shapes exist.
pub fn detect_source(
    boards: &[Container],
    schemas: &[BoardSchema],
    bound: Option<&str>,
    today: NaiveDate,
) -> Option<SprintSource> {
    let workspace_of = |id: &str| {
        boards
            .iter()
            .find(|b| b.id == id)
            .and_then(|b| b.workspace.clone())
    };
    let name_of = |id: &str| {
        boards
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.name.clone())
            .or_else(|| schemas.iter().find(|s| s.id == id).map(|s| s.name.clone()))
    };
    // monday dev: a board with a sprint link, and the board it links to.
    let mut dev = Vec::new();
    for schema in schemas {
        let roles = BoardRoles::detect(schema);
        let Some(column) = roles.get(Role::Sprint) else {
            continue;
        };
        let linked = schema.relation_boards(column);
        let sprints_board = linked
            .iter()
            .find(|id| name_of(id).is_some_and(|n| words(&n).iter().any(|w| w.starts_with("sprint"))))
            .or(linked.first())
            .cloned()
            .or_else(|| {
                let workspace = workspace_of(&schema.id);
                boards
                    .iter()
                    .filter(|b| b.id != schema.id && b.workspace == workspace)
                    .find(|b| matches!(words(&b.name).as_slice(), [w] if w == "sprints" || w == "sprint"))
                    .map(|b| b.id.clone())
            });
        if let Some(sprints_board) = sprints_board {
            dev.push(SprintSource::DevBoards {
                sprints_board,
                tasks_board: schema.id.clone(),
                sprint_column: column.to_owned(),
            });
        }
    }
    // One board per sprint: the family of boards named like sprints.
    let family: Vec<&Container> = boards
        .iter()
        .filter(|b| parse_sprint_name(&b.name, today).is_some())
        .collect();
    let workspace = bound
        .filter(|id| {
            family.iter().any(|b| b.id == *id)
                || boards
                    .iter()
                    .any(|b| b.id == *id && looks_like_backlog(&b.name))
        })
        .and_then(workspace_of)
        .or_else(|| {
            // The workspace with the most sprint boards.
            let mut counts: Vec<(Option<String>, usize)> = Vec::new();
            for board in &family {
                match counts.iter_mut().find(|(w, _)| *w == board.workspace) {
                    Some((_, n)) => *n += 1,
                    None => counts.push((board.workspace.clone(), 1)),
                }
            }
            counts
                .into_iter()
                .max_by_key(|(_, n)| *n)
                .and_then(|(w, _)| w)
        });
    let per_board = (!family.is_empty()).then(|| {
        let backlog_board = boards
            .iter()
            .filter(|b| workspace.is_none() || b.workspace == workspace)
            .filter(|b| parse_sprint_name(&b.name, today).is_none())
            .find(|b| looks_like_backlog(&b.name))
            .map(|b| b.id.clone());
        SprintSource::BoardPerSprint {
            boards: Vec::new(),
            workspace: workspace.clone(),
            backlog_board,
        }
    });
    let bound_in = |source: &SprintSource| {
        let Some(bound) = bound else { return false };
        match source {
            SprintSource::LinearCycles { .. }
            | SprintSource::GitHubIterations { .. }
            | SprintSource::JiraBoard { .. }
            | SprintSource::WholeBoard { .. } => false,
            SprintSource::DevBoards {
                sprints_board,
                tasks_board,
                ..
            } => bound == sprints_board || bound == tasks_board,
            SprintSource::BoardPerSprint { backlog_board, .. } => {
                backlog_board.as_deref() == Some(bound) || family.iter().any(|b| b.id == bound)
            }
        }
    };
    if let Some(found) = dev.iter().find(|s| bound_in(s)) {
        return Some(found.clone());
    }
    if per_board.as_ref().is_some_and(bound_in) {
        return per_board;
    }
    per_board.or_else(|| dev.into_iter().next())
}

/// The group a card lands in on a sprint's board: one titled like the
/// sprint, else the first that is not archived, else the first.
pub fn landing_group<'a>(schema: &'a BoardSchema, sprint_name: Option<&str>) -> Option<&'a Group> {
    let named = sprint_name.and_then(|name| {
        schema
            .groups
            .iter()
            .find(|g| g.title.trim().eq_ignore_ascii_case(name.trim()))
    });
    named
        .or_else(|| {
            schema.groups.iter().find(|g| {
                !words(&g.title)
                    .iter()
                    .any(|w| w == "archived" || w == "archive")
            })
        })
        .or(schema.groups.first())
}

/// A source of another provider's, handed to monday.com.
fn not_monday() -> TrackerError {
    TrackerError::Api("This sprint source is not monday.com's.".into())
}

impl SprintTracker for Monday {
    /// The binding's sprint source, else the detected one. Detection reads
    /// the board list and the schemas of the bound board, the extra boards
    /// and up to four boards named like task boards.
    fn sprint_source(
        &self,
        cache: &Cache,
        binding: &TrackerBinding,
        today: NaiveDate,
    ) -> Result<Option<SprintSource>, TrackerError> {
        if let Some(source) = &binding.sprint_source {
            return Ok(Some(source.clone()));
        }
        let boards = board_list(self, cache, false)?;
        let mut ids: Vec<String> = Vec::new();
        ids.push(binding.board.clone());
        ids.extend(binding.extra_boards.iter().cloned());
        ids.extend(
            boards
                .iter()
                .filter(|b| {
                    let w = words(&b.name);
                    w.iter()
                        .any(|x| x == "tasks" || x == "task" || x == "backlog")
                })
                .take(4)
                .map(|b| b.id.clone()),
        );
        let mut seen = std::collections::HashSet::new();
        ids.retain(|id| !id.is_empty() && seen.insert(id.clone()));
        let schemas: Vec<BoardSchema> = ids
            .iter()
            .filter_map(|id| board_schema(self, cache, id).ok())
            .collect();
        Ok(detect_source(
            &boards,
            &schemas,
            Some(&binding.board),
            today,
        ))
    }

    fn sprints(
        &self,
        cache: &Cache,
        binding: &TrackerBinding,
        source: &SprintSource,
        refresh: bool,
        today: NaiveDate,
    ) -> Result<Vec<Sprint>, TrackerError> {
        match source {
            SprintSource::LinearCycles { .. }
            | SprintSource::GitHubIterations { .. }
            | SprintSource::JiraBoard { .. }
            | SprintSource::WholeBoard { .. } => Err(not_monday()),
            SprintSource::DevBoards { sprints_board, .. } => {
                let snapshot = board_snapshot(self, cache, sprints_board, refresh)?;
                let roles = binding.roles_for(&snapshot.schema);
                Ok(dev_sprints(&snapshot, &roles, today))
            }
            SprintSource::BoardPerSprint {
                boards, workspace, ..
            } => {
                let all = board_list(self, cache, refresh)?;
                Ok(per_board_sprints(&all, boards, workspace.as_deref(), today))
            }
        }
    }

    /// The sprint's board, or the Tasks board's items linked to the sprint
    /// (filtered here: one cached fetch serves every sprint).
    fn sprint_items(
        &self,
        cache: &Cache,
        source: &SprintSource,
        sprint: &Sprint,
        refresh: bool,
    ) -> Result<BoardSnapshot, TrackerError> {
        match source {
            SprintSource::LinearCycles { .. }
            | SprintSource::GitHubIterations { .. }
            | SprintSource::JiraBoard { .. }
            | SprintSource::WholeBoard { .. } => Err(not_monday()),
            SprintSource::DevBoards {
                tasks_board,
                sprint_column,
                ..
            } => {
                let mut snapshot = board_snapshot(self, cache, tasks_board, refresh)?;
                snapshot.items.retain(|item| {
                    item.cell(sprint_column)
                        .is_some_and(|c| c.ids.contains(&sprint.id))
                });
                Ok(snapshot)
            }
            SprintSource::BoardPerSprint { .. } => {
                board_snapshot(self, cache, &sprint.board_id, refresh)
            }
        }
    }

    /// The backlog board's items, or the Tasks board's items linked to no
    /// sprint. `None` without a backlog board.
    fn backlog_items(
        &self,
        cache: &Cache,
        source: &SprintSource,
        refresh: bool,
    ) -> Result<Option<BoardSnapshot>, TrackerError> {
        match source {
            SprintSource::LinearCycles { .. }
            | SprintSource::GitHubIterations { .. }
            | SprintSource::JiraBoard { .. }
            | SprintSource::WholeBoard { .. } => Err(not_monday()),
            SprintSource::DevBoards {
                tasks_board,
                sprint_column,
                ..
            } => {
                let mut snapshot = board_snapshot(self, cache, tasks_board, refresh)?;
                snapshot
                    .items
                    .retain(|item| item.cell(sprint_column).is_none_or(|c| c.ids.is_empty()));
                Ok(Some(snapshot))
            }
            SprintSource::BoardPerSprint { backlog_board, .. } => match backlog_board {
                Some(board) => board_snapshot(self, cache, board, refresh).map(Some),
                None => Ok(None),
            },
        }
    }

    /// Dev boards relink the task; one board per sprint moves the item to
    /// the target's board.
    fn move_to_sprint(
        &self,
        cache: &Cache,
        source: &SprintSource,
        item: &str,
        target: Option<&Sprint>,
    ) -> Result<(), TrackerError> {
        match source {
            SprintSource::LinearCycles { .. }
            | SprintSource::GitHubIterations { .. }
            | SprintSource::JiraBoard { .. }
            | SprintSource::WholeBoard { .. } => Err(not_monday()),
            SprintSource::DevBoards {
                tasks_board,
                sprint_column,
                ..
            } => {
                let ids: Vec<String> = target.map(|s| vec![s.id.clone()]).unwrap_or_default();
                self.set_relation(tasks_board, item, sprint_column, &ids)
            }
            SprintSource::BoardPerSprint { backlog_board, .. } => {
                let (board, name) = match target {
                    Some(sprint) => (sprint.board_id.as_str(), Some(sprint.name.as_str())),
                    None => (
                        backlog_board.as_deref().ok_or_else(|| {
                            TrackerError::Api("Choose a backlog board first.".into())
                        })?,
                        None,
                    ),
                };
                let schema = board_schema(self, cache, board)?;
                let group = landing_group(&schema, name).ok_or_else(|| {
                    TrackerError::Api("That board has no group to move into.".into())
                })?;
                self.move_item_to_board(board, &group.id, item)
            }
        }
    }

    /// On the Tasks board, linked to the sprint (dev boards), or on the
    /// sprint's board, in its landing group (one board per sprint).
    fn create_card(
        &self,
        cache: &Cache,
        source: &SprintSource,
        sprint: Option<&Sprint>,
        title: &str,
    ) -> Result<String, TrackerError> {
        match source {
            SprintSource::LinearCycles { .. }
            | SprintSource::GitHubIterations { .. }
            | SprintSource::JiraBoard { .. }
            | SprintSource::WholeBoard { .. } => Err(not_monday()),
            SprintSource::DevBoards {
                tasks_board,
                sprint_column,
                ..
            } => {
                let id = self.create_item(tasks_board, None, title, &serde_json::json!({}))?;
                if let Some(sprint) = sprint {
                    self.set_relation(
                        tasks_board,
                        &id,
                        sprint_column,
                        std::slice::from_ref(&sprint.id),
                    )?;
                }
                Ok(id)
            }
            SprintSource::BoardPerSprint { backlog_board, .. } => {
                let (board, name) = match sprint {
                    Some(sprint) => (sprint.board_id.as_str(), Some(sprint.name.as_str())),
                    None => (
                        backlog_board.as_deref().ok_or_else(|| {
                            TrackerError::Api("Choose a backlog board first.".into())
                        })?,
                        None,
                    ),
                };
                let schema = board_schema(self, cache, board)?;
                let group = landing_group(&schema, name).map(|g| g.id.clone());
                self.create_item(board, group.as_deref(), title, &serde_json::json!({}))
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrations::{
        monday::Transport,
        sprint::{
            active_sprint, load,
            tests::{board, cell, day, item, schema, sprint_schema},
        },
        Cell, Provider, WorkItem,
    };
    use serde_json::{json, Value};
    use std::sync::{Arc, Mutex};

    #[test]
    fn sprint_names_are_read_with_the_closest_year() {
        let today = day(2026, 12, 5);
        let s = parse_sprint_name("Sprint 14 (16/11 - 30/11)", today).unwrap();
        assert_eq!(
            (s.number, s.start, s.end),
            (Some(14), day(2026, 11, 16), day(2026, 11, 30))
        );
        let s = parse_sprint_name("Sprint 15 (01/12 – 15/12)", today).unwrap();
        assert_eq!((s.start, s.end), (day(2026, 12, 1), day(2026, 12, 15)));
        // Across new year.
        let s = parse_sprint_name("Sprint 17 (29/12 - 12/01)", today).unwrap();
        assert_eq!((s.start, s.end), (day(2026, 12, 29), day(2027, 1, 12)));
        // In January, a December sprint is last year's.
        let s = parse_sprint_name("Sprint 15 (01/12 - 15/12)", day(2027, 1, 3)).unwrap();
        assert_eq!(s.start, day(2026, 12, 1));
        // An early-January sprint seen in December is next year's.
        let s = parse_sprint_name("Sprint 18 (13/01 - 26/01)", today).unwrap();
        assert_eq!(s.start, day(2027, 1, 13));
        // Explicit years win.
        let s = parse_sprint_name("Sprint 3 (1.2.2025 - 14.2.2025)", today).unwrap();
        assert_eq!((s.start, s.end), (day(2025, 2, 1), day(2025, 2, 14)));
        let s = parse_sprint_name("sprint #9 (28/02/25-13/03)", today).unwrap();
        assert_eq!((s.number, s.end), (Some(9), day(2025, 3, 13)));
        assert!(parse_sprint_name("Sprint-Ready", today).is_none());
        assert!(parse_sprint_name("Sprints", today).is_none());
        assert!(parse_sprint_name("Release 16/11 - 30/11", today).is_none());
        assert!(parse_sprint_name("Sprint 1 (31/02 - 10/03)", today).is_none());
    }

    #[test]
    fn states_and_the_active_sprint_follow_today() {
        let today = day(2026, 12, 5);
        let boards = [
            board("14", "Sprint 14 (16/11 - 30/11)", "PRODUCT HUB"),
            board("15", "Sprint 15 (01/12 - 15/12)", "PRODUCT HUB"),
            board("16", "Sprint 16 (16/12 - 29/12)", "PRODUCT HUB"),
            board("r", "Sprint-Ready", "PRODUCT HUB"),
            board("x", "Sprint 2 (01/12 - 15/12)", "Other"),
        ];
        let sprints = per_board_sprints(&boards, &[], Some("PRODUCT HUB"), today);
        let states: Vec<_> = sprints.iter().map(|s| (s.id.as_str(), s.state)).collect();
        assert_eq!(
            states,
            [
                ("14", SprintState::Completed),
                ("15", SprintState::Active),
                ("16", SprintState::Planned)
            ]
        );
        assert_eq!(active_sprint(&sprints, today).unwrap().id, "15");
        assert_eq!(sprints[1].days_left(today), Some(11));
        assert_eq!(sprints[1].days_left(day(2026, 12, 15)), Some(1));
        assert_eq!(sprints[0].days_left(today), Some(0));
        // Between sprints: the next planned one.
        let gap = per_board_sprints(&boards[..1], &[], None, today);
        assert_eq!(
            active_sprint(&gap, today).unwrap().id,
            "14",
            "only a completed one"
        );
        let ahead = per_board_sprints(&[boards[0].clone(), boards[2].clone()], &[], None, today);
        assert_eq!(active_sprint(&ahead, today).unwrap().id, "16");
        // An explicit list keeps boards whose names do not parse.
        let listed = per_board_sprints(&boards, &["r".into(), "15".into()], None, today);
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[1].name, "Sprint-Ready");
    }

    #[test]
    fn detection_prefers_the_shape_the_bound_board_belongs_to() {
        let today = day(2026, 12, 5);
        let boards = [
            board("ready", "Sprint-Ready", "PRODUCT HUB"),
            board("s14", "Sprint 14 (16/11 - 30/11)", "PRODUCT HUB"),
            board("epics", "Epics", "Dev"),
            board("sprints", "Sprints", "Dev"),
            board("tasks", "Tasks", "Dev"),
        ];
        let mut tasks = schema(
            "tasks",
            "Tasks",
            &[
                ("task_sprint", "Sprint", "board_relation"),
                ("task_epic", "Epic", "board_relation"),
            ],
        );
        tasks.relations = vec![
            ("task_sprint".into(), vec!["sprints".into()]),
            ("task_epic".into(), vec!["epics".into()]),
        ];
        let dev = SprintSource::DevBoards {
            sprints_board: "sprints".into(),
            tasks_board: "tasks".into(),
            sprint_column: "task_sprint".into(),
        };
        let per_board = SprintSource::BoardPerSprint {
            boards: vec![],
            workspace: Some("PRODUCT HUB".into()),
            backlog_board: Some("ready".into()),
        };
        let schemas = [tasks.clone()];
        assert_eq!(
            detect_source(&boards, &schemas, Some("tasks"), today),
            Some(dev.clone())
        );
        assert_eq!(
            detect_source(&boards, &schemas, Some("ready"), today),
            Some(per_board.clone())
        );
        assert_eq!(
            detect_source(&boards, &schemas, Some("s14"), today),
            Some(per_board.clone())
        );
        assert_eq!(
            detect_source(&boards, &schemas, None, today),
            Some(per_board)
        );
        // Without sprint boards, the dev boards; without relation settings,
        // the workspace's "Sprints" board.
        tasks.relations.clear();
        assert_eq!(
            detect_source(&boards[2..], &[tasks], None, today),
            Some(dev)
        );
        assert_eq!(detect_source(&boards[2..], &[], None, today), None);
    }

    #[test]
    fn dev_sprints_read_timeline_flags_and_goal() {
        let today = day(2026, 12, 5);
        let schema = schema(
            "sprints",
            "Sprints",
            &[
                ("timeline", "Sprint timeline", "timeline"),
                ("active", "Sprint activation", "checkbox"),
                ("completed", "Sprint completed", "checkbox"),
                ("goals", "Sprint goals", "long_text"),
            ],
        );
        let roles = BoardRoles::detect(&schema);
        let sprint = |id: &str, name: &str, cells: Vec<Cell>| WorkItem {
            title: name.into(),
            statuses: vec![],
            people: vec![],
            ..item(id, None, cells)
        };
        let snapshot = BoardSnapshot {
            schema,
            items: vec![
                sprint(
                    "a",
                    "Sprint 1",
                    vec![
                        cell("timeline", "timeline", "2026-11-16 - 2026-11-29"),
                        cell("completed", "checkbox", "true"),
                    ],
                ),
                sprint(
                    "b",
                    "Sprint 2",
                    vec![
                        cell("timeline", "timeline", "2026-11-30 - 2026-12-13"),
                        cell("goals", "long_text", "Ship login"),
                    ],
                ),
                // Marked active though its dates are ahead.
                sprint(
                    "c",
                    "Sprint 3",
                    vec![
                        cell("timeline", "timeline", "2026-12-14 - 2026-12-27"),
                        cell("active", "checkbox", "true"),
                    ],
                ),
            ],
            ..Default::default()
        };
        let sprints = dev_sprints(&snapshot, &roles, today);
        let states: Vec<_> = sprints.iter().map(|s| s.state).collect();
        assert_eq!(
            states,
            [
                SprintState::Completed,
                SprintState::Active,
                SprintState::Active
            ]
        );
        assert_eq!(sprints[1].goal.as_deref(), Some("Ship login"));
        assert_eq!(sprints[1].number, Some(2));
        assert_eq!(
            active_sprint(&sprints, today).unwrap().id,
            "c",
            "the latest started active one"
        );
    }

    #[test]
    fn landing_groups_skip_archived_ones() {
        let mut schema = sprint_schema();
        let group = |id: &str, title: &str| Group {
            id: id.into(),
            title: title.into(),
            color: None,
        };
        schema.groups = vec![
            group("arch", "Archived (ClickUp)"),
            group("g15", "Sprint 15 (01/12 - 15/12)"),
            group("new", "New Group"),
        ];
        assert_eq!(
            landing_group(&schema, Some("Sprint 15 (01/12 - 15/12)"))
                .unwrap()
                .id,
            "g15"
        );
        assert_eq!(landing_group(&schema, None).unwrap().id, "g15");
        assert_eq!(landing_group(&schema, Some("other")).unwrap().id, "g15");
    }

    /// Answers requests in turn and keeps what was sent.
    #[derive(Clone, Default)]
    struct Script {
        answers: Arc<Mutex<Vec<Value>>>,
        sent: Arc<Mutex<Vec<Value>>>,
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

    #[test]
    fn load_opens_the_active_sprint_board_from_the_cache_and_one_request() {
        let today = day(2026, 12, 5);
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path(), Provider::Monday);
        cache
            .save_boards(&[
                board("s14", "Sprint 14 (16/11 - 30/11)", "P"),
                board("s15", "Sprint 15 (01/12 - 15/12)", "P"),
                board("ready", "Sprint-Ready", "P"),
            ])
            .unwrap();
        let first = json!({ "data": { "boards": [ {
            "id": "s15", "name": "Sprint 15 (01/12 - 15/12)",
            "columns": [
                { "id": "status", "title": "Status", "type": "status", "settings": { "labels": [
                    { "label": "Working on it", "index": 0 }, { "label": "Done", "index": 1 } ] } },
                { "id": "sp", "title": "Sprint Points", "type": "numbers", "settings": {} }
            ],
            "groups": [ { "id": "g", "title": "Sprint 15 (01/12 - 15/12)" } ],
            "items_page": { "cursor": null, "items": [ {
                "id": "1", "name": "Login", "board": { "id": "s15" },
                "column_values": [
                    { "id": "status", "type": "status", "text": "Done", "label": "Done" },
                    { "id": "sp", "type": "numbers", "text": "8" } ] } ] }
        } ] } });
        let script = Script {
            answers: Arc::new(Mutex::new(vec![first])),
            ..Default::default()
        };
        let client = Monday::with_transport("tok".into(), Box::new(script.clone()));
        let binding = TrackerBinding {
            board: "ready".into(),
            sprint_source: Some(SprintSource::BoardPerSprint {
                boards: vec![],
                workspace: Some("P".into()),
                backlog_board: Some("ready".into()),
            }),
            ..Default::default()
        };
        let view = load(&client, &cache, &binding, None, false, today)
            .unwrap()
            .unwrap();
        assert_eq!(view.sprints.len(), 2);
        assert_eq!(view.board.sprint.as_ref().unwrap().id, "s15");
        assert_eq!(view.board.summary.points_done, 8.0);
        assert_eq!(view.board.lanes[1].cards[0].title, "Login");
        assert_eq!(
            script.sent.lock().unwrap().len(),
            2,
            "the board and its views; the board list came from the cache"
        );
        // The second open is all cache.
        let again = load(&client, &cache, &binding, Some("s15"), false, today)
            .unwrap()
            .unwrap();
        assert_eq!(again.board.summary.cards, 1);
        assert_eq!(script.sent.lock().unwrap().len(), 2);
        // Moving the card back to the backlog goes to the backlog's first group.
        cache
            .save_board(&BoardSnapshot {
                schema: BoardSchema {
                    id: "ready".into(),
                    groups: vec![Group {
                        id: "topics".into(),
                        title: "Ready".into(),
                        color: None,
                    }],
                    ..Default::default()
                },
                fetched_at: crate::time::now_ms(),
                ..Default::default()
            })
            .unwrap();
        script
            .answers
            .lock()
            .unwrap()
            .push(json!({ "data": { "move_item_to_board": { "id": "1" } } }));
        client
            .move_to_sprint(&cache, &view.source, "1", None)
            .unwrap();
        let sent = script.sent.lock().unwrap();
        assert_eq!(
            sent[2]["variables"],
            json!({ "board": "ready", "group": "topics", "item": "1" })
        );
    }

    #[test]
    fn a_new_card_lands_on_the_tasks_board_linked_to_the_sprint() {
        let script = Script {
            answers: Arc::new(Mutex::new(vec![
                json!({ "data": { "create_item": { "id": "77" } } }),
                json!({ "data": { "change_column_value": { "id": "77" } } }),
            ])),
            ..Default::default()
        };
        let client = Monday::with_transport("tok".into(), Box::new(script.clone()));
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path(), Provider::Monday);
        let source = SprintSource::DevBoards {
            sprints_board: "sprints".into(),
            tasks_board: "tasks".into(),
            sprint_column: "task_sprint".into(),
        };
        let sprint = crate::integrations::sprint::Sprint {
            id: "s1".into(),
            name: "Sprint 1".into(),
            board_id: "sprints".into(),
            number: Some(1),
            start: None,
            end: None,
            state: SprintState::Active,
            goal: None,
        };
        let id = client
            .create_card(&cache, &source, Some(&sprint), "Fix login")
            .unwrap();
        assert_eq!(id, "77");
        let sent = script.sent.lock().unwrap();
        assert_eq!(sent[0]["variables"]["board"], "tasks");
        assert_eq!(sent[1]["variables"]["column"], "task_sprint");
    }
}
