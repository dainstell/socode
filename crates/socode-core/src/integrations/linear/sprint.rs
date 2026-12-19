//! Linear's cycles as the Sprint board's sprints ([`SprintSource::LinearCycles`]).
//!
//! One cached fetch of the team's issues serves every cycle and the
//! backlog: an issue's cycle is its [`CYCLE_COLUMN`] link, as a monday dev
//! task's sprint is its relation column.
use super::{nodes, opt_text, text, Linear, CYCLE_COLUMN};
use crate::integrations::{
    sprint::{board_snapshot, sort_sprints, Sprint, SprintSource, SprintState, SprintTracker},
    BoardSnapshot, Cache, TrackerBinding, TrackerError,
};
use chrono::{DateTime, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Cycles that ended longer ago than this are left out of the picker.
const PAST_DAYS: i64 = 180;

/// A team's cycles as last fetched.
#[derive(Debug, Default, Serialize, Deserialize)]
struct CachedCycles {
    fetched_at: u64,
    cycles: Vec<Value>,
}

fn cycles_file(team: &str) -> String {
    format!("cycles-{team}")
}

/// A cycle's local day; `end` is the day before the cycle's (exclusive) end.
fn day(value: &Value, key: &str, end: bool) -> Option<NaiveDate> {
    let at = DateTime::parse_from_rfc3339(&text(value, key)).ok()?;
    let at = if end {
        at - chrono::Duration::seconds(1)
    } else {
        at
    };
    Some(at.with_timezone(&Local).date_naive())
}

/// A cycle of team `team` as a sprint.
fn sprint_of_cycle(cycle: &Value, team: &str, today: NaiveDate) -> Sprint {
    let number = cycle
        .get("number")
        .and_then(Value::as_f64)
        .map(|n| n as u32);
    let (start, end) = (day(cycle, "startsAt", false), day(cycle, "endsAt", true));
    let state = if cycle.get("completedAt").is_some_and(|c| !c.is_null()) {
        SprintState::Completed
    } else if cycle.get("isActive").and_then(Value::as_bool) == Some(true) {
        SprintState::Active
    } else {
        SprintState::from_dates(start, end, today)
    };
    Sprint {
        id: text(cycle, "id"),
        name: opt_text(cycle, "name").unwrap_or_else(|| match number {
            Some(n) => format!("Cycle {n}"),
            None => "Cycle".into(),
        }),
        board_id: team.to_owned(),
        number,
        start,
        end,
        state,
        goal: opt_text(cycle, "description"),
    }
}

fn team_of(source: &SprintSource) -> Result<&str, TrackerError> {
    match source {
        SprintSource::LinearCycles { team } => Ok(team),
        _ => Err(TrackerError::Api(
            "This sprint source is not Linear's.".into(),
        )),
    }
}

impl SprintTracker for Linear {
    /// The binding's source, else the bound team's cycles.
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
            (!binding.board.is_empty()).then(|| SprintSource::LinearCycles {
                team: binding.board.clone(),
            }),
        )
    }

    /// The team's cycles; from the cache while fresh, and when Linear
    /// cannot be reached.
    fn sprints(
        &self,
        cache: &Cache,
        _binding: &TrackerBinding,
        source: &SprintSource,
        refresh: bool,
        today: NaiveDate,
    ) -> Result<Vec<Sprint>, TrackerError> {
        let team = team_of(source)?;
        let cached: Option<CachedCycles> = cache.json(&cycles_file(team));
        let fresh = cached.as_ref().is_some_and(|c| {
            crate::time::now_ms().saturating_sub(c.fetched_at)
                < crate::integrations::cache::FRESH_MS
        });
        let cycles = match cached {
            Some(cached) if fresh && !refresh => cached.cycles,
            cached => {
                let since = (chrono::Utc::now() - chrono::Duration::days(PAST_DAYS)).to_rfc3339();
                let asked = self.query(
                    "query ($id: String!, $since: DateTimeOrDuration!) { team(id: $id) { \
                       cycles(first: 100, filter: { endsAt: { gt: $since } }) { nodes { \
                         id number name description startsAt endsAt completedAt isActive } } } }",
                    json!({ "id": team, "since": since }),
                );
                match (asked, cached) {
                    (Ok(data), _) => {
                        let cycles = nodes(data.pointer("/team/cycles"));
                        let _ = cache.save_json(
                            &cycles_file(team),
                            &CachedCycles {
                                fetched_at: crate::time::now_ms(),
                                cycles: cycles.clone(),
                            },
                        );
                        cycles
                    }
                    (Err(_), Some(cached)) => cached.cycles,
                    (Err(error), None) => return Err(error),
                }
            }
        };
        let mut sprints: Vec<Sprint> = cycles
            .iter()
            .map(|cycle| sprint_of_cycle(cycle, team, today))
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
        let mut snapshot = board_snapshot(self, cache, team_of(source)?, refresh)?;
        snapshot.items.retain(|item| {
            item.cell(CYCLE_COLUMN)
                .is_some_and(|c| c.ids.contains(&sprint.id))
        });
        Ok(snapshot)
    }

    /// The team's issues in no cycle.
    fn backlog_items(
        &self,
        cache: &Cache,
        source: &SprintSource,
        refresh: bool,
    ) -> Result<Option<BoardSnapshot>, TrackerError> {
        let mut snapshot = board_snapshot(self, cache, team_of(source)?, refresh)?;
        snapshot
            .items
            .retain(|item| item.cell(CYCLE_COLUMN).is_none_or(|c| c.ids.is_empty()));
        Ok(Some(snapshot))
    }

    fn move_to_sprint(
        &self,
        _cache: &Cache,
        _source: &SprintSource,
        item: &str,
        target: Option<&Sprint>,
    ) -> Result<(), TrackerError> {
        self.set_cycle(item, target.map(|s| s.id.as_str()))
    }

    /// An issue of the team, in the cycle.
    fn create_card(
        &self,
        _cache: &Cache,
        source: &SprintSource,
        sprint: Option<&Sprint>,
        title: &str,
    ) -> Result<String, TrackerError> {
        let team = team_of(source)?;
        let mut input = json!({ "teamId": team, "title": title });
        if let Some(sprint) = sprint {
            input["cycleId"] = json!(sprint.id);
        }
        let data = self.query(
            "mutation ($input: IssueCreateInput!) { issueCreate(input: $input) { success issue { identifier } } }",
            json!({ "input": input }),
        )?;
        opt_text(&data, "/issueCreate/issue/identifier")
            .ok_or_else(|| TrackerError::Api("Linear did not make the issue.".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{client, issue, issues_answer, team_answer};
    use super::*;
    use crate::integrations::{
        sprint::{active_sprint, load},
        Provider,
    };

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn cycles_are_sprints_and_issues_find_theirs() {
        let today = Local::now().date_naive();
        let at = |d: NaiveDate| {
            d.and_hms_opt(0, 0, 0)
                .unwrap()
                .and_local_timezone(Local)
                .unwrap()
                .to_rfc3339()
        };
        let start = today - chrono::Duration::days(3);
        let end = today + chrono::Duration::days(11);
        let cycles = json!({ "data": { "team": { "cyclesEnabled": true, "cycles": { "nodes": [
            { "id": "c14", "number": 14, "name": null, "startsAt": at(start), "endsAt": at(end),
              "completedAt": null, "isActive": true, "description": "Ship login" },
            { "id": "c13", "number": 13, "name": "Hardening",
              "startsAt": at(start - chrono::Duration::days(14)), "endsAt": at(start),
              "completedAt": "2026-01-01T00:00:00Z", "isActive": false }
        ] } } } });
        let (client, script) = client(vec![
            cycles,
            team_answer(),
            issues_answer(vec![
                issue("ENG-1", "In Progress", Some("c14")),
                issue("ENG-2", "Todo", None),
                issue("ENG-3", "Done", Some("c13")),
            ]),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path(), Provider::Linear);
        let binding = TrackerBinding {
            board: "t1".into(),
            ..Default::default()
        };
        let view = load(&client, &cache, &binding, None, false, today)
            .unwrap()
            .unwrap();
        assert_eq!(
            view.source,
            SprintSource::LinearCycles { team: "t1".into() }
        );
        let names: Vec<&str> = view.sprints.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Hardening", "Cycle 14"]);
        let current = view.board.sprint.as_ref().unwrap();
        assert_eq!(
            (current.id.as_str(), current.state),
            ("c14", SprintState::Active)
        );
        assert_eq!(
            (current.start, current.end),
            (Some(start), Some(end - chrono::Duration::days(1)))
        );
        assert_eq!(current.goal.as_deref(), Some("Ship login"));
        assert_eq!(active_sprint(&view.sprints, today).unwrap().id, "c14");
        let cards: Vec<&str> = view.board.cards().map(|c| c.id.as_str()).collect();
        assert_eq!(cards, ["ENG-1"]);
        assert_eq!(view.board.summary.points_total, 3.0);
        // The backlog is the same cached fetch: issues in no cycle.
        let backlog = client
            .backlog_items(&cache, &view.source, false)
            .unwrap()
            .unwrap();
        let ids: Vec<&str> = backlog.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["ENG-2"]);
        assert_eq!(
            script.sent.lock().unwrap().len(),
            3,
            "cycles, team, one page"
        );
        // Offline, the cache answers.
        let offline = Linear::offline();
        let again = load(&offline, &cache, &binding, None, true, today)
            .unwrap()
            .unwrap();
        assert_eq!(again.sprints.len(), 2);
        assert_eq!(again.board.cards().count(), 1);
        // Moving a card sets its cycle.
        script
            .answers
            .lock()
            .unwrap()
            .push(json!({ "data": { "issueUpdate": { "success": true } } }));
        client
            .move_to_sprint(&cache, &view.source, "ENG-2", Some(current))
            .unwrap();
        let sent = script.sent.lock().unwrap();
        assert_eq!(sent[3]["variables"]["input"], json!({ "cycleId": "c14" }));
    }

    #[test]
    fn a_cycle_without_flags_takes_its_state_from_its_dates() {
        let cycle = json!({ "id": "c", "number": 3, "startsAt": "2026-12-14T00:00:00Z",
            "endsAt": "2026-12-28T00:00:00Z", "completedAt": null, "isActive": false });
        let sprint = sprint_of_cycle(&cycle, "t1", day(2026, 12, 5));
        assert_eq!(
            (sprint.state, sprint.number),
            (SprintState::Planned, Some(3))
        );
        assert_eq!(sprint.name, "Cycle 3");
    }

    #[test]
    fn a_new_card_is_an_issue_in_the_cycle() {
        let (client, script) = client(vec![json!({ "data": { "issueCreate": {
            "success": true, "issue": { "identifier": "ENG-42" } } } })]);
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path(), Provider::Linear);
        let source = SprintSource::LinearCycles { team: "t1".into() };
        let cycle = sprint_of_cycle(
            &json!({ "id": "c14", "number": 14 }),
            "t1",
            day(2026, 12, 5),
        );
        let id = client
            .create_card(&cache, &source, Some(&cycle), "Fix login")
            .unwrap();
        assert_eq!(id, "ENG-42");
        let sent = script.sent.lock().unwrap();
        assert_eq!(
            sent[0]["variables"]["input"],
            json!({ "teamId": "t1", "title": "Fix login", "cycleId": "c14" })
        );
    }
}
