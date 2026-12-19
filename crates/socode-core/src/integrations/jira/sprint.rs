//! A Jira scrum board's sprints ([`SprintSource::JiraBoard`]).
//!
//! One cached fetch of the board's issues serves every sprint and the
//! backlog: the Agile API names each issue's sprint and the closed ones it
//! went through, kept as the [`SPRINT`] column's links.
use super::{encode, list, opt_text, text, Jira, SPRINT};
use crate::integrations::{
    sprint::{board_snapshot, sort_sprints, Sprint, SprintSource, SprintState, SprintTracker},
    BoardSnapshot, Cache, TrackerBinding, TrackerError,
};
use chrono::{DateTime, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Closed sprints that ended longer ago than this are left out.
const PAST_DAYS: i64 = 180;

/// A board's sprints as last fetched.
#[derive(Debug, Default, Serialize, Deserialize)]
struct CachedSprints {
    fetched_at: u64,
    sprints: Vec<Value>,
}

fn sprints_file(board: &str) -> String {
    format!("sprints-{board}")
}

fn day(value: &Value, key: &str) -> Option<NaiveDate> {
    let at = DateTime::parse_from_rfc3339(&text(value, key)).ok()?;
    Some(at.with_timezone(&Local).date_naive())
}

/// A Jira sprint as a sprint of board `board`.
fn sprint_of(sprint: &Value, board: &str, today: NaiveDate) -> Sprint {
    let (start, end) = (day(sprint, "startDate"), day(sprint, "endDate"));
    let name = text(sprint, "name");
    Sprint {
        id: text(sprint, "id"),
        number: crate::integrations::roles::words(&name)
            .iter()
            .rev()
            .find_map(|w| w.parse().ok()),
        name,
        board_id: board.to_owned(),
        start,
        end,
        state: match text(sprint, "state").as_str() {
            "closed" => SprintState::Completed,
            "active" => SprintState::Active,
            "future" => SprintState::Planned,
            _ => SprintState::from_dates(start, end, today),
        },
        goal: opt_text(sprint, "goal"),
    }
}

fn board_of(source: &SprintSource) -> Result<&str, TrackerError> {
    match source {
        SprintSource::JiraBoard { board } => Ok(board),
        _ => Err(TrackerError::Api(
            "This sprint source is not a Jira board's.".into(),
        )),
    }
}

impl Jira {
    /// The board's sprints: every open one, and the closed ones that ended
    /// in the last [`PAST_DAYS`] days.
    fn fetch_sprints(&self, board: &str) -> Result<Vec<Value>, TrackerError> {
        let since = Local::now().date_naive() - chrono::Duration::days(PAST_DAYS);
        let mut sprints = Vec::new();
        for page in 0..10 {
            let answer = self.get(&format!(
                "/rest/agile/1.0/board/{}/sprint?state=active,future,closed&maxResults=50&startAt={}",
                encode(board),
                page * 50
            ))?;
            let values = list(answer.get("values"));
            sprints.extend(
                values
                    .iter()
                    .filter(|s| {
                        text(s, "state") != "closed"
                            || day(s, "endDate").is_none_or(|end| end >= since)
                    })
                    .cloned(),
            );
            if answer.get("isLast").and_then(Value::as_bool) != Some(false) || values.is_empty() {
                break;
            }
        }
        Ok(sprints)
    }
}

impl SprintTracker for Jira {
    /// The binding's source, else the bound board's sprints.
    fn sprint_source(
        &self,
        _cache: &Cache,
        binding: &TrackerBinding,
        _today: NaiveDate,
    ) -> Result<Option<SprintSource>, TrackerError> {
        if let Some(source) = &binding.sprint_source {
            return Ok(Some(source.clone()));
        }
        Ok(
            (!binding.board.is_empty()).then(|| SprintSource::JiraBoard {
                board: binding.board.clone(),
            }),
        )
    }

    /// The board's sprints; from the cache while fresh, and when Jira
    /// cannot be reached.
    fn sprints(
        &self,
        cache: &Cache,
        _binding: &TrackerBinding,
        source: &SprintSource,
        refresh: bool,
        today: NaiveDate,
    ) -> Result<Vec<Sprint>, TrackerError> {
        let board = board_of(source)?;
        let cached: Option<CachedSprints> = cache.json(&sprints_file(board));
        let fresh = cached.as_ref().is_some_and(|c| {
            crate::time::now_ms().saturating_sub(c.fetched_at)
                < crate::integrations::cache::FRESH_MS
        });
        let found = match cached {
            Some(cached) if fresh && !refresh => cached.sprints,
            cached => match (self.fetch_sprints(board), cached) {
                (Ok(sprints), _) => {
                    let _ = cache.save_json(
                        &sprints_file(board),
                        &CachedSprints {
                            fetched_at: crate::time::now_ms(),
                            sprints: sprints.clone(),
                        },
                    );
                    sprints
                }
                (Err(_), Some(cached)) => cached.sprints,
                (Err(error), None) => return Err(error),
            },
        };
        let mut sprints: Vec<Sprint> = found.iter().map(|s| sprint_of(s, board, today)).collect();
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
        let mut snapshot = board_snapshot(self, cache, board_of(source)?, refresh)?;
        snapshot.items.retain(|item| {
            item.cell(SPRINT)
                .is_some_and(|c| c.ids.contains(&sprint.id))
        });
        Ok(snapshot)
    }

    /// The board's issues in no open sprint.
    fn backlog_items(
        &self,
        cache: &Cache,
        source: &SprintSource,
        refresh: bool,
    ) -> Result<Option<BoardSnapshot>, TrackerError> {
        let mut snapshot = board_snapshot(self, cache, board_of(source)?, refresh)?;
        // The sprint column's text is the open sprint's name.
        snapshot
            .items
            .retain(|item| item.cell(SPRINT).is_none_or(|c| c.text.is_empty()));
        Ok(Some(snapshot))
    }

    fn move_to_sprint(
        &self,
        _cache: &Cache,
        _source: &SprintSource,
        item: &str,
        target: Option<&Sprint>,
    ) -> Result<(), TrackerError> {
        self.move_issues(&[item], target.map(|s| s.id.as_str()))
    }

    /// An issue of the board's project, in the sprint.
    fn create_card(
        &self,
        _cache: &Cache,
        source: &SprintSource,
        sprint: Option<&Sprint>,
        title: &str,
    ) -> Result<String, TrackerError> {
        let key = self.create_issue(board_of(source)?, title)?;
        if let Some(sprint) = sprint {
            self.move_issues(&[&key], Some(&sprint.id))?;
        }
        Ok(key)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{answer_schema, client, issue};
    use super::*;
    use crate::integrations::{sprint::load, Provider};
    use serde_json::json;

    #[test]
    fn a_board_s_sprints_and_backlog_come_from_one_fetch() {
        let today = Local::now().date_naive();
        let at = |d: NaiveDate| format!("{}T09:00:00.000Z", d.format("%Y-%m-%d"));
        let (client, script) = client();
        script.answer(
            "/rest/agile/1.0/board/7/sprint",
            json!({ "isLast": true, "values": [
                { "id": 13, "name": "ENG Sprint 13", "state": "closed",
                  "startDate": at(today - chrono::Duration::days(17)), "endDate": at(today - chrono::Duration::days(4)) },
                { "id": 12, "name": "ENG Sprint 12", "state": "closed",
                  "startDate": "2020-01-01T00:00:00.000Z", "endDate": "2020-01-14T00:00:00.000Z" },
                { "id": 14, "name": "ENG Sprint 14", "state": "active", "goal": "Ship login",
                  "startDate": at(today - chrono::Duration::days(3)), "endDate": at(today + chrono::Duration::days(10)) },
                { "id": 15, "name": "ENG Sprint 15", "state": "future" }
            ] }),
        );
        answer_schema(&script);
        script.answer(
            "/rest/agile/1.0/board/7/issue",
            json!({ "total": 3, "issues": [
                issue("ENG-2", "In Progress", Some("14"), &["13"]),
                issue("ENG-3", "To Do", None, &[]),
                issue("ENG-4", "Done", None, &["13"])
            ] }),
        );
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path(), Provider::Jira);
        let binding = TrackerBinding {
            board: "7".into(),
            ..Default::default()
        };
        let view = load(&client, &cache, &binding, None, false, today)
            .unwrap()
            .unwrap();
        assert_eq!(view.source, SprintSource::JiraBoard { board: "7".into() });
        let states: Vec<_> = view
            .sprints
            .iter()
            .map(|s| (s.name.as_str(), s.state))
            .collect();
        assert_eq!(
            states,
            [
                ("ENG Sprint 13", SprintState::Completed),
                ("ENG Sprint 14", SprintState::Active),
                ("ENG Sprint 15", SprintState::Planned)
            ],
            "long-closed sprints stay out"
        );
        let current = view.board.sprint.clone().unwrap();
        assert_eq!(
            (current.number, current.goal.as_deref()),
            (Some(14), Some("Ship login"))
        );
        let cards: Vec<&str> = view.board.cards().map(|c| c.id.as_str()).collect();
        assert_eq!(cards, ["ENG-2"]);
        assert_eq!(view.board.summary.points_total, 5.0);
        let backlog = client
            .backlog_items(&cache, &view.source, false)
            .unwrap()
            .unwrap();
        let ids: Vec<&str> = backlog.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["ENG-3", "ENG-4"]);
        script.answer("/rest/agile/1.0/sprint/14/issue", Value::Null);
        client
            .move_to_sprint(&cache, &view.source, "ENG-3", Some(&current))
            .unwrap();
        let sent = script.sent.lock().unwrap();
        let last = sent.last().unwrap();
        assert_eq!(
            (last.0.as_str(), last.2.clone().unwrap()),
            ("POST", json!({ "issues": ["ENG-3"] }))
        );
    }

    #[test]
    fn a_new_card_is_a_task_of_the_board_s_project_in_the_sprint() {
        let (client, script) = client();
        script.answer(
            "/rest/agile/1.0/board/7",
            json!({ "location": { "projectKey": "ENG" } }),
        );
        script.answer(
            "/rest/api/3/issue/createmeta/ENG/issuetypes",
            json!({ "issueTypes": [
                { "id": "5", "name": "Sub-task", "subtask": true },
                { "id": "10", "name": "Story", "subtask": false },
                { "id": "11", "name": "Task", "subtask": false } ] }),
        );
        script.answer("/rest/api/3/issue", json!({ "key": "ENG-50" }));
        script.answer("/rest/agile/1.0/sprint/14/issue", Value::Null);
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path(), Provider::Jira);
        let source = SprintSource::JiraBoard { board: "7".into() };
        let sprint = sprint_of(
            &json!({ "id": 14, "name": "ENG Sprint 14", "state": "active" }),
            "7",
            Local::now().date_naive(),
        );
        let key = client
            .create_card(&cache, &source, Some(&sprint), "Fix login")
            .unwrap();
        assert_eq!(key, "ENG-50");
        let sent = script.sent.lock().unwrap();
        assert_eq!(
            sent[2].2.clone().unwrap(),
            json!({ "fields": { "project": { "key": "ENG" }, "summary": "Fix login", "issuetype": { "id": "11" } } })
        );
        assert_eq!(sent[3].2.clone().unwrap(), json!({ "issues": ["ENG-50"] }));
    }
}
