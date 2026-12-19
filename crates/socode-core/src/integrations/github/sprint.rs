//! A GitHub project's iteration field as the Sprint board's sprints
//! ([`SprintSource::GitHubIterations`]).
//!
//! One cached fetch of the project's items serves every iteration and the
//! backlog: an item's iteration is its value in the iteration field, kept
//! as that column's link (`ids`).
use super::{text, GitHubProjects};
use crate::integrations::{
    roles::words,
    sprint::{board_snapshot, sort_sprints, Sprint, SprintSource, SprintState, SprintTracker},
    BoardSchema, BoardSnapshot, Cache, TrackerBinding, TrackerError,
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// A field's iterations as last fetched.
#[derive(Debug, Default, Serialize, Deserialize)]
struct CachedIterations {
    fetched_at: u64,
    iterations: Vec<Value>,
    completed: Vec<Value>,
}

fn iterations_file(field: &str) -> String {
    format!("iterations-{field}")
}

/// The project's iteration field: one named like a sprint or iteration,
/// else the first.
pub fn iteration_field(schema: &BoardSchema) -> Option<String> {
    let fields: Vec<_> = schema.columns_of("board_relation").collect();
    fields
        .iter()
        .find(|c| {
            words(&c.title)
                .iter()
                .any(|w| w.starts_with("sprint") || w.starts_with("iteration"))
        })
        .or(fields.first())
        .map(|c| c.id.clone())
}

/// An iteration as a sprint; `completed` ones are over whatever the dates.
fn sprint_of_iteration(
    iteration: &Value,
    project: &str,
    completed: bool,
    today: NaiveDate,
) -> Sprint {
    let start = NaiveDate::parse_from_str(&text(iteration, "startDate"), "%Y-%m-%d").ok();
    let days = iteration
        .get("duration")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let end = start
        .filter(|_| days > 0)
        .map(|s| s + chrono::Duration::days(days - 1));
    let name = text(iteration, "title");
    Sprint {
        id: text(iteration, "id"),
        number: words(&name).iter().find_map(|w| w.parse().ok()),
        name,
        board_id: project.to_owned(),
        start,
        end,
        state: if completed {
            SprintState::Completed
        } else {
            SprintState::from_dates(start, end, today)
        },
        goal: None,
    }
}

fn source_of(source: &SprintSource) -> Result<(&str, &str), TrackerError> {
    match source {
        SprintSource::GitHubIterations { project, field } => Ok((project, field)),
        _ => Err(TrackerError::Api(
            "This sprint source is not a GitHub project's.".into(),
        )),
    }
}

impl SprintTracker for GitHubProjects {
    /// The binding's source, else the bound project's iteration field.
    fn sprint_source(
        &self,
        cache: &Cache,
        binding: &TrackerBinding,
        _today: NaiveDate,
    ) -> Result<Option<SprintSource>, TrackerError> {
        if let Some(source) = &binding.sprint_source {
            return Ok(Some(source.clone()));
        }
        if binding.board.is_empty() {
            return Ok(None);
        }
        // The whole project, cached: the board reads it next anyway.
        let schema = board_snapshot(self, cache, &binding.board, false)?.schema;
        // Without an iteration field, the project is one kanban.
        Ok(Some(match iteration_field(&schema) {
            Some(field) => SprintSource::GitHubIterations {
                project: binding.board.clone(),
                field,
            },
            None => SprintSource::WholeBoard {
                provider: crate::integrations::Provider::GitHub,
                board: binding.board.clone(),
            },
        }))
    }

    /// The field's iterations; from the cache while fresh, and when GitHub
    /// cannot be reached.
    fn sprints(
        &self,
        cache: &Cache,
        _binding: &TrackerBinding,
        source: &SprintSource,
        refresh: bool,
        today: NaiveDate,
    ) -> Result<Vec<Sprint>, TrackerError> {
        let (project, field) = source_of(source)?;
        let cached: Option<CachedIterations> = cache.json(&iterations_file(field));
        let fresh = cached.as_ref().is_some_and(|c| {
            crate::time::now_ms().saturating_sub(c.fetched_at)
                < crate::integrations::cache::FRESH_MS
        });
        let found = match cached {
            Some(cached) if fresh && !refresh => cached,
            cached => {
                let asked = self.query(
                    "query ($id: ID!) { node(id: $id) { ... on ProjectV2IterationField { configuration { \
                       iterations { id title startDate duration } \
                       completedIterations { id title startDate duration } } } } }",
                    json!({ "id": field }),
                );
                match (asked, cached) {
                    (Ok(data), _) => {
                        let list = |key: &str| {
                            data.pointer(&format!("/node/configuration/{key}"))
                                .and_then(Value::as_array)
                                .cloned()
                                .unwrap_or_default()
                        };
                        let found = CachedIterations {
                            fetched_at: crate::time::now_ms(),
                            iterations: list("iterations"),
                            completed: list("completedIterations"),
                        };
                        let _ = cache.save_json(&iterations_file(field), &found);
                        found
                    }
                    (Err(_), Some(cached)) => cached,
                    (Err(error), None) => return Err(error),
                }
            }
        };
        let mut sprints: Vec<Sprint> = (found.completed.iter())
            .map(|i| sprint_of_iteration(i, project, true, today))
            .chain((found.iterations.iter()).map(|i| sprint_of_iteration(i, project, false, today)))
            .collect();
        sort_sprints(&mut sprints);
        Ok(sprints)
    }

    fn sprint_items(
        &self,
        cache: &Cache,
        source: &SprintSource,
        sprint: &Sprint,
        refresh: bool,
    ) -> Result<BoardSnapshot, TrackerError> {
        let (project, field) = source_of(source)?;
        let mut snapshot = board_snapshot(self, cache, project, refresh)?;
        snapshot
            .items
            .retain(|item| item.cell(field).is_some_and(|c| c.ids.contains(&sprint.id)));
        Ok(snapshot)
    }

    /// The project's items in no iteration.
    fn backlog_items(
        &self,
        cache: &Cache,
        source: &SprintSource,
        refresh: bool,
    ) -> Result<Option<BoardSnapshot>, TrackerError> {
        let (project, field) = source_of(source)?;
        let mut snapshot = board_snapshot(self, cache, project, refresh)?;
        snapshot
            .items
            .retain(|item| item.cell(field).is_none_or(|c| c.ids.is_empty()));
        Ok(Some(snapshot))
    }

    fn move_to_sprint(
        &self,
        _cache: &Cache,
        source: &SprintSource,
        item: &str,
        target: Option<&Sprint>,
    ) -> Result<(), TrackerError> {
        let (project, field) = source_of(source)?;
        self.set_iteration(project, item, field, target.map(|s| s.id.as_str()))
    }

    /// A draft issue in the project, in the iteration.
    fn create_card(
        &self,
        _cache: &Cache,
        source: &SprintSource,
        sprint: Option<&Sprint>,
        title: &str,
    ) -> Result<String, TrackerError> {
        let (project, field) = match source {
            SprintSource::WholeBoard { board, .. } => (board.as_str(), None),
            source => {
                let (project, field) = source_of(source)?;
                (project, Some(field))
            }
        };
        let id = self.add_draft(project, title)?;
        if let (Some(field), Some(sprint)) = (field, sprint) {
            self.set_iteration(project, &id, field, Some(&sprint.id))?;
        }
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{client, item, project_answer};
    use super::*;
    use crate::integrations::{sprint::load, Provider};

    #[test]
    fn iterations_are_sprints_and_items_find_theirs() {
        let today = chrono::Local::now().date_naive();
        let day = |d: NaiveDate| d.format("%Y-%m-%d").to_string();
        let iterations = json!({ "data": { "node": { "configuration": {
            "iterations": [
                { "id": "it14", "title": "Sprint 14", "startDate": day(today - chrono::Duration::days(3)), "duration": 14 },
                { "id": "it15", "title": "Sprint 15", "startDate": day(today + chrono::Duration::days(11)), "duration": 14 }
            ],
            "completedIterations": [
                { "id": "it13", "title": "Sprint 13", "startDate": day(today - chrono::Duration::days(17)), "duration": 14 }
            ] } } } });
        let (client, script) = client(vec![
            project_answer(vec![
                item("PVTI_1", 1, "In Progress", Some("it14")),
                item("PVTI_2", 2, "Todo", None),
                item("PVTI_3", 3, "Done", Some("it13")),
            ]),
            iterations,
        ]);
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path(), Provider::GitHub);
        let binding = TrackerBinding {
            board: "PVT_1".into(),
            ..Default::default()
        };
        let view = load(&client, &cache, &binding, None, false, today)
            .unwrap()
            .unwrap();
        assert_eq!(
            view.source,
            SprintSource::GitHubIterations {
                project: "PVT_1".into(),
                field: "PVTIF_sprint".into()
            }
        );
        let states: Vec<_> = view
            .sprints
            .iter()
            .map(|s| (s.name.as_str(), s.state))
            .collect();
        assert_eq!(
            states,
            [
                ("Sprint 13", SprintState::Completed),
                ("Sprint 14", SprintState::Active),
                ("Sprint 15", SprintState::Planned)
            ]
        );
        let current = view.board.sprint.clone().unwrap();
        assert_eq!(current.number, Some(14));
        assert_eq!(current.end, Some(today + chrono::Duration::days(10)));
        let cards: Vec<&str> = view.board.cards().map(|c| c.id.as_str()).collect();
        assert_eq!(cards, ["PVTI_1"]);
        let backlog = client
            .backlog_items(&cache, &view.source, false)
            .unwrap()
            .unwrap();
        assert_eq!(backlog.items.len(), 1);
        assert_eq!(
            script.sent.lock().unwrap().len(),
            2,
            "the project, its iterations"
        );
        script.answers.lock().unwrap().push(json!({ "data": {} }));
        client
            .move_to_sprint(&cache, &view.source, "PVTI_2", Some(&current))
            .unwrap();
        let sent = script.sent.lock().unwrap();
        assert_eq!(
            sent[2]["variables"]["input"],
            json!({ "projectId": "PVT_1", "itemId": "PVTI_2", "fieldId": "PVTIF_sprint",
                    "value": { "iterationId": "it14" } })
        );
    }

    #[test]
    fn a_project_without_iterations_is_one_kanban() {
        let today = chrono::Local::now().date_naive();
        let mut project = project_answer(vec![
            item("PVTI_1", 1, "In Progress", None),
            item("PVTI_2", 2, "Todo", None),
        ]);
        let fields = project.pointer_mut("/data/node/fields/nodes").unwrap();
        fields
            .as_array_mut()
            .unwrap()
            .retain(|f| f["dataType"] != "ITERATION");
        let (client, script) = client(vec![project]);
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path(), Provider::GitHub);
        let binding = TrackerBinding {
            board: "PVT_1".into(),
            ..Default::default()
        };
        let view = load(&client, &cache, &binding, None, false, today)
            .unwrap()
            .unwrap();
        assert_eq!(
            view.source,
            SprintSource::WholeBoard {
                provider: Provider::GitHub,
                board: "PVT_1".into()
            }
        );
        assert_eq!(view.sprints.len(), 1);
        assert_eq!(view.board.sprint.as_ref().unwrap().name, "Roadmap");
        assert_eq!(
            view.board.cards().count(),
            2,
            "every item, no iteration needed"
        );
        assert_eq!(script.sent.lock().unwrap().len(), 1, "the project alone");
        assert!(
            crate::integrations::sprint::backlog(&client, &cache, &view.source, false)
                .unwrap()
                .is_none()
        );
        assert!(crate::integrations::sprint::move_card(
            &client,
            &cache,
            &view.source,
            "PVTI_1",
            None
        )
        .is_err());
    }

    #[test]
    fn a_new_card_is_a_draft_in_the_iteration_or_the_whole_board() {
        let draft =
            json!({ "data": { "addProjectV2DraftIssue": { "projectItem": { "id": "PVTI_9" } } } });
        let (client, script) = client(vec![draft.clone(), json!({ "data": {} }), draft]);
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path(), Provider::GitHub);
        let source = SprintSource::GitHubIterations {
            project: "PVT_1".into(),
            field: "PVTIF_sprint".into(),
        };
        let today = chrono::Local::now().date_naive();
        let sprint = sprint_of_iteration(
            &json!({ "id": "it14", "title": "Sprint 14" }),
            "PVT_1",
            false,
            today,
        );
        assert_eq!(
            client
                .create_card(&cache, &source, Some(&sprint), "Fix login")
                .unwrap(),
            "PVTI_9"
        );
        let whole = SprintSource::WholeBoard {
            provider: Provider::GitHub,
            board: "PVT_1".into(),
        };
        client
            .create_card(&cache, &whole, None, "Dark mode")
            .unwrap();
        let sent = script.sent.lock().unwrap();
        assert_eq!(
            sent[0]["variables"]["input"],
            json!({ "projectId": "PVT_1", "title": "Fix login" })
        );
        assert_eq!(
            sent[1]["variables"]["input"]["value"],
            json!({ "iterationId": "it14" })
        );
        assert_eq!(sent.len(), 3, "a whole board sets no iteration");
    }
}
