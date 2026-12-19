//! The Sprint board's pure parts: what is saved, the filters, swimlanes,
//! people and dates as the board shows them, keyboard steps between cards,
//! and the optimistic moves a drag makes before monday.com answers (with
//! their undo for when it refuses).
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use socode_core::integrations::{
    StatusCell,
    sprint::{Card, Lane, Sprint, SprintBoard, Tag},
    views::BoardView,
};
use std::collections::{BTreeMap, BTreeSet};

/// How the board splits into rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Swimlane {
    #[default]
    None,
    Assignee,
    Priority,
}

impl Swimlane {
    pub(crate) const ALL: [Swimlane; 3] = [Swimlane::None, Swimlane::Assignee, Swimlane::Priority];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Swimlane::None => "None",
            Swimlane::Assignee => "Assignee",
            Swimlane::Priority => "Priority",
        }
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            Swimlane::None => "none",
            Swimlane::Assignee => "assignee",
            Swimlane::Priority => "priority",
        }
    }
}

/// A board picked on the Sprint board for a project without a binding.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PickedBoard {
    pub id: String,
    pub name: String,
}

/// Sprint mode's choices, saved with the workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SprintPrefs {
    /// Project path → the board picked for it (projects whose
    /// `.socode/integrations.json` binds no board).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub boards: BTreeMap<String, PickedBoard>,
    pub swimlane: Swimlane,
    /// The backlog panel is open.
    pub backlog: bool,
    /// Board key (the binding's board) → the monday view that opens by
    /// default there.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pinned_views: BTreeMap<String, PinnedView>,
    /// Board key → the lanes' order and the hidden lanes.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub lanes: BTreeMap<String, LaneLayout>,
    /// The My sprint panel is in the right panel's strip.
    pub panel: bool,
    /// Projects whose mode bar leaves Sprint out though they have a board
    /// ("Hide Sprint" in the mode menu).
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub hidden: BTreeSet<String>,
}

/// A monday view pinned as a board's default: its id, and its name for
/// boards made from one template (one board per sprint), whose views have
/// new ids but the same names.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PinnedView {
    pub id: String,
    pub name: String,
}

/// The view a board opens on: the pinned one (by id, else by name), else
/// "All" (`None`).
pub(crate) fn default_view<'a>(
    views: &'a [BoardView],
    pin: Option<&PinnedView>,
) -> Option<&'a BoardView> {
    let pin = pin?;
    views
        .iter()
        .find(|v| v.id == pin.id)
        .or_else(|| views.iter().find(|v| v.name == pin.name))
}

/// The user's arrangement of a board's lanes, by lane title.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct LaneLayout {
    /// Titles in the order shown; lanes not named keep monday's order after
    /// the named ones. Empty: monday's order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
}

impl LaneLayout {
    pub(crate) fn is_empty(&self) -> bool {
        self.order.is_empty() && self.hidden.is_empty()
    }

    /// Every lane of `lanes` by index, in the order shown, hidden ones too.
    pub(crate) fn arrange(&self, lanes: &[Lane]) -> Vec<usize> {
        let mut out: Vec<usize> = self
            .order
            .iter()
            .filter_map(|title| lanes.iter().position(|l| l.title() == title))
            .collect();
        for ix in 0..lanes.len() {
            if !out.contains(&ix) {
                // A lane the saved order does not know goes after the lane
                // monday puts before it.
                let after = (0..ix).rev().find_map(|p| out.iter().position(|o| *o == p));
                out.insert(after.map_or(0, |a| a + 1), ix);
            }
        }
        out
    }

    /// The lanes shown, by index, in order.
    pub(crate) fn shown(&self, lanes: &[Lane]) -> Vec<usize> {
        self.arrange(lanes)
            .into_iter()
            .filter(|ix| !self.hidden.iter().any(|h| h == lanes[*ix].title()))
            .collect()
    }

    /// Moves lane `title` to place `to` of the shown lanes (hidden lanes
    /// keep their places among the rest).
    pub(crate) fn move_lane(&mut self, lanes: &[Lane], title: &str, to: usize) {
        let mut titles: Vec<String> = self
            .arrange(lanes)
            .into_iter()
            .map(|ix| lanes[ix].title().to_owned())
            .collect();
        let Some(from) = titles.iter().position(|t| t == title) else {
            return;
        };
        let shown: Vec<String> = titles
            .iter()
            .filter(|t| !self.hidden.contains(t))
            .cloned()
            .collect();
        let moving = titles.remove(from);
        let others: Vec<&String> = shown.iter().filter(|t| **t != moving).collect();
        let at = match others.get(to) {
            Some(before) => titles
                .iter()
                .position(|t| t == *before)
                .unwrap_or(titles.len()),
            None => match others.last() {
                Some(last) => titles
                    .iter()
                    .position(|t| t == *last)
                    .map_or(titles.len(), |p| p + 1),
                None => titles.len(),
            },
        };
        titles.insert(at, moving);
        self.order = titles;
    }

    pub(crate) fn set_hidden(&mut self, title: &str, hidden: bool) {
        self.hidden.retain(|h| h != title);
        if hidden {
            self.hidden.push(title.to_owned());
        }
    }
}

/// What the toolbar keeps of the cards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Filters {
    /// Matches titles and item ids, case-insensitively.
    pub query: String,
    /// Only cards the signed-in user is assigned to.
    pub mine: bool,
    /// Assignee names; any of them.
    pub people: BTreeSet<String>,
    /// Priority labels; any of them.
    pub priorities: BTreeSet<String>,
    /// Type labels; any of them.
    pub kinds: BTreeSet<String>,
}

impl Filters {
    /// Whether anything but the search narrows the board.
    pub(crate) fn narrowing(&self) -> usize {
        usize::from(self.mine) + self.people.len() + self.priorities.len() + self.kinds.len()
    }

    /// Whether `card` stays. `me` is the signed-in user's id; without it
    /// "Only mine" keeps nothing.
    pub(crate) fn matches(&self, card: &Card, me: Option<&str>) -> bool {
        let query = self.query.trim().to_lowercase();
        if !query.is_empty() {
            let query = query.trim_start_matches('#');
            if !card.title.to_lowercase().contains(query) && !card.id.contains(query) {
                return false;
            }
        }
        if self.mine && !me.is_some_and(|me| card.people_ids.iter().any(|id| id == me)) {
            return false;
        }
        if !self.people.is_empty() && !card.people.iter().any(|p| self.people.contains(p)) {
            return false;
        }
        if !self.priorities.is_empty()
            && !card
                .priority
                .as_ref()
                .is_some_and(|p| self.priorities.contains(&p.label))
        {
            return false;
        }
        if !self.kinds.is_empty() && !card.kind.iter().any(|k| self.kinds.contains(k)) {
            return false;
        }
        true
    }

    pub(crate) fn toggle(set: &mut BTreeSet<String>, value: &str) {
        if !set.remove(value) {
            set.insert(value.to_owned());
        }
    }
}

/// Someone on the board's cards.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Person {
    /// The monday user id, when the card's names and ids line up (teams
    /// have names but no user id).
    pub id: Option<String>,
    pub name: String,
    /// How many cards they are on.
    pub cards: usize,
}

/// The people on `cards`, busiest first.
pub(crate) fn people<'a>(cards: impl Iterator<Item = &'a Card>) -> Vec<Person> {
    let mut seen: BTreeMap<String, Person> = BTreeMap::new();
    for card in cards {
        let ids = (card.people.len() == card.people_ids.len()).then_some(&card.people_ids);
        for (ix, name) in card.people.iter().enumerate() {
            let person = seen.entry(name.clone()).or_insert_with(|| Person {
                id: None,
                name: name.clone(),
                cards: 0,
            });
            person.cards += 1;
            if person.id.is_none() {
                person.id = ids.and_then(|ids| ids.get(ix)).cloned();
            }
        }
    }
    let mut people: Vec<Person> = seen.into_values().collect();
    people.sort_by(|a, b| b.cards.cmp(&a.cards).then_with(|| a.name.cmp(&b.name)));
    people
}

/// The priorities on `cards`, each once, in the order first seen.
pub(crate) fn priorities<'a>(cards: impl Iterator<Item = &'a Card>) -> Vec<Tag> {
    let mut tags: Vec<Tag> = Vec::new();
    for tag in cards.filter_map(|c| c.priority.as_ref()) {
        if !tag.label.is_empty() && !tags.iter().any(|t| t.label == tag.label) {
            tags.push(tag.clone());
        }
    }
    tags
}

/// The type labels on `cards`, sorted.
pub(crate) fn kinds<'a>(cards: impl Iterator<Item = &'a Card>) -> Vec<String> {
    let set: BTreeSet<String> = cards.flat_map(|c| c.kind.iter().cloned()).collect();
    set.into_iter().collect()
}

/// "Ada Lovelace" → "AL", "ada" → "A".
pub(crate) fn initials(name: &str) -> String {
    let mut words = name.split_whitespace().filter_map(|w| w.chars().next());
    let first = words.next();
    let last = words.next_back();
    first
        .into_iter()
        .chain(last)
        .flat_map(char::to_uppercase)
        .collect()
}

/// A hue (0–1) for someone's avatar, the same for the same name.
pub(crate) fn avatar_hue(name: &str) -> f32 {
    let hash = name
        .bytes()
        .fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
    (hash % 360) as f32 / 360.
}

/// "Dec 5".
pub(crate) fn short_date(day: NaiveDate) -> String {
    day.format("%b %-d").to_string()
}

/// "Dec 1 – Dec 15"; `None` for an undated sprint.
pub(crate) fn range_label(sprint: &Sprint) -> Option<String> {
    match (sprint.start, sprint.end) {
        (Some(start), Some(end)) => Some(format!("{} – {}", short_date(start), short_date(end))),
        (Some(start), None) => Some(format!("From {}", short_date(start))),
        (None, Some(end)) => Some(format!("Until {}", short_date(end))),
        (None, None) => None,
    }
}

/// "3 days left", "Last day", "Ended".
pub(crate) fn days_left_label(days: i64) -> String {
    match days {
        ..=0 => "Ended".into(),
        1 => "Last day".into(),
        n => format!("{n} days left"),
    }
}

/// `5`, `2.5`.
pub(crate) fn points_label(points: f64) -> String {
    if points.fract().abs() < 0.001 {
        format!("{}", points.round() as i64)
    } else {
        format!("{:.1}", points)
    }
}

/// Where a card sits: its lane and its place in it.
pub(crate) fn position(board: &SprintBoard, id: &str) -> Option<(usize, usize)> {
    board.lanes.iter().enumerate().find_map(|(lane, l)| {
        l.cards
            .iter()
            .position(|c| c.id == id)
            .map(|index| (lane, index))
    })
}

/// The lane a card's status puts it in; "No status" (the last lane) when
/// no lane has its label.
pub(crate) fn lane_for(board: &SprintBoard, card: &Card) -> usize {
    let label = card.status.as_ref().map(|s| s.label.as_str());
    board
        .lanes
        .iter()
        .position(|l| label.is_some() && l.label.as_deref() == label)
        .or_else(|| board.lanes.iter().position(|l| l.label.is_none()))
        .unwrap_or(board.lanes.len().saturating_sub(1))
}

/// A card taken from where it was, to put back when monday.com refuses.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Moved {
    pub card: Card,
    pub lane: usize,
    pub index: usize,
}

/// Gives `card` the status of `lane`.
pub(crate) fn restatus(card: &mut Card, lane: &Lane, column: Option<&str>) {
    card.status = lane.label.as_ref().map(|label| StatusCell {
        column: column
            .map(str::to_owned)
            .or_else(|| card.status.as_ref().map(|s| s.column.clone()))
            .unwrap_or_default(),
        label: label.clone(),
        color: lane.color.clone(),
    });
    card.done = lane.done;
}

/// Moves card `id` to place `index` of lane `to`, with that lane's status.
/// Answers what it was before, or `None` when the card or lane is unknown.
pub(crate) fn move_card(
    board: &mut SprintBoard,
    id: &str,
    to: usize,
    index: usize,
) -> Option<Moved> {
    if to >= board.lanes.len() {
        return None;
    }
    let moved = take_card(board, id)?;
    let mut card = moved.card.clone();
    let column = board.status_column.clone();
    restatus(&mut card, &board.lanes[to], column.as_deref());
    let lane = &mut board.lanes[to].cards;
    lane.insert(index.min(lane.len()), card);
    recount(board);
    Some(moved)
}

/// Takes card `id` off the board (into the backlog, say).
pub(crate) fn take_card(board: &mut SprintBoard, id: &str) -> Option<Moved> {
    let (lane, index) = position(board, id)?;
    let card = board.lanes[lane].cards.remove(index);
    recount(board);
    Some(Moved { card, lane, index })
}

/// Puts `card` at place `index` of lane `to` (clamped), with that lane's
/// status: a card coming from the backlog.
pub(crate) fn put_card(board: &mut SprintBoard, mut card: Card, to: usize, index: usize) {
    let Some(lane) = board.lanes.get(to) else {
        return;
    };
    let column = board.status_column.clone();
    restatus(&mut card, lane, column.as_deref());
    let cards = &mut board.lanes[to].cards;
    cards.insert(index.min(cards.len()), card);
    recount(board);
}

/// Undoes a move: the card goes back where it was, as it was.
pub(crate) fn revert(board: &mut SprintBoard, moved: Moved) {
    for lane in &mut board.lanes {
        lane.cards.retain(|c| c.id != moved.card.id);
    }
    if let Some(lane) = board.lanes.get_mut(moved.lane) {
        let index = moved.index.min(lane.cards.len());
        lane.cards.insert(index, moved.card);
    }
    recount(board);
}

/// Replaces the card with `card`'s id where it is; an edit's optimistic
/// copy or its undo. A changed status moves it to its lane.
pub(crate) fn replace_card(board: &mut SprintBoard, card: Card) {
    let Some((lane, index)) = position(board, &card.id) else {
        return;
    };
    let to = lane_for(board, &card);
    if to == lane {
        board.lanes[lane].cards[index] = card;
    } else {
        board.lanes[lane].cards.remove(index);
        board.lanes[to].cards.push(card);
    }
    recount(board);
}

/// The summary after cards moved: counts, points and progress again; the
/// days left stay.
pub(crate) fn recount(board: &mut SprintBoard) {
    let summary = &mut board.summary;
    summary.cards = 0;
    summary.done = 0;
    summary.points_total = 0.;
    summary.points_done = 0.;
    for card in board.lanes.iter().flat_map(|l| &l.cards) {
        let points = card.points.unwrap_or(0.);
        summary.cards += 1;
        summary.points_total += points;
        if card.done {
            summary.done += 1;
            summary.points_done += points;
        }
    }
    summary.progress = if summary.points_total > 0. {
        (summary.points_done / summary.points_total) as f32
    } else if summary.cards > 0 {
        summary.done as f32 / summary.cards as f32
    } else {
        0.
    };
}

/// One row of the board when it is split into swimlanes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub key: String,
    pub color: Option<String>,
}

pub(crate) const UNASSIGNED: &str = "Unassigned";
pub(crate) const NO_PRIORITY: &str = "No priority";

/// The row `card` sits in: its first assignee, or its priority.
pub(crate) fn row_key(card: &Card, swimlane: Swimlane) -> String {
    match swimlane {
        Swimlane::None => String::new(),
        Swimlane::Assignee => card
            .people
            .first()
            .cloned()
            .unwrap_or_else(|| UNASSIGNED.into()),
        Swimlane::Priority => card
            .priority
            .as_ref()
            .map(|p| p.label.clone())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| NO_PRIORITY.into()),
    }
}

/// The rows of the cards `keep` keeps: people by name with "Unassigned"
/// last, priorities as first seen with "No priority" last.
pub(crate) fn rows<'a>(cards: impl Iterator<Item = &'a Card>, swimlane: Swimlane) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    for card in cards {
        let key = row_key(card, swimlane);
        if !rows.iter().any(|r| r.key == key) {
            let color = (swimlane == Swimlane::Priority)
                .then(|| card.priority.as_ref().and_then(|p| p.color.clone()))
                .flatten();
            rows.push(Row { key, color });
        }
    }
    let last = match swimlane {
        Swimlane::Assignee => UNASSIGNED,
        Swimlane::Priority => NO_PRIORITY,
        Swimlane::None => return rows,
    };
    if swimlane == Swimlane::Assignee {
        rows.sort_by_key(|a| a.key.to_lowercase());
    }
    if let Some(ix) = rows.iter().position(|r| r.key == last) {
        let row = rows.remove(ix);
        rows.push(row);
    }
    rows
}

/// An arrow key's way between cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Left,
    Right,
    Up,
    Down,
}

/// The card an arrow key goes to. `columns` are the card ids each lane
/// shows, left to right. With nothing selected, the first card.
pub(crate) fn step(columns: &[Vec<String>], current: Option<&str>, step: Step) -> Option<String> {
    let first = || columns.iter().find_map(|c| c.first().cloned());
    let Some(current) = current else {
        return first();
    };
    let Some((col, row)) = columns
        .iter()
        .enumerate()
        .find_map(|(c, ids)| ids.iter().position(|id| id == current).map(|r| (c, r)))
    else {
        return first();
    };
    match step {
        Step::Up => Some(columns[col][row.saturating_sub(1)].clone()),
        Step::Down => Some(columns[col][(row + 1).min(columns[col].len() - 1)].clone()),
        Step::Left | Step::Right => {
            let mut lanes: Box<dyn Iterator<Item = usize>> = if step == Step::Left {
                Box::new((0..col).rev())
            } else {
                Box::new(col + 1..columns.len())
            };
            match lanes.find(|c| !columns[*c].is_empty()) {
                Some(c) => Some(columns[c][row.min(columns[c].len() - 1)].clone()),
                None => Some(current.to_owned()),
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use socode_core::integrations::sprint::Summary;

    pub(crate) fn card(id: &str, title: &str, status: Option<&str>) -> Card {
        Card {
            provider: socode_core::integrations::Provider::Monday,
            id: id.into(),
            board_id: "b".into(),
            title: title.into(),
            url: String::new(),
            group: None,
            status: status.map(|label| StatusCell {
                column: "status".into(),
                label: label.into(),
                color: None,
            }),
            done: status == Some("Done"),
            priority: None,
            people: Vec::new(),
            people_ids: Vec::new(),
            points: None,
            start: None,
            due: None,
            kind: Vec::new(),
            epic: Vec::new(),
            module: Vec::new(),
            sprint_ids: Vec::new(),
            sprint_name: None,
            subitems: 0,
            updated_at: None,
            number: None,
        }
    }

    fn lane(label: Option<&str>, done: bool, cards: Vec<Card>) -> Lane {
        Lane {
            label: label.map(str::to_owned),
            color: Some("green".into()),
            done,
            cards,
        }
    }

    fn board() -> SprintBoard {
        let mut a = card("1", "Fix login", Some("To do"));
        a.points = Some(3.);
        let mut b = card("2", "Add export", Some("To do"));
        b.points = Some(5.);
        let mut c = card("3", "Write docs", Some("Done"));
        c.points = Some(2.);
        let mut board = SprintBoard {
            sprint: None,
            board_id: "b".into(),
            roles: Default::default(),
            status_column: Some("status".into()),
            lanes: vec![
                lane(Some("To do"), false, vec![a, b]),
                lane(Some("Done"), true, vec![c]),
                lane(None, false, vec![]),
            ],
            summary: Summary::default(),
            truncated: false,
            fetched_at: 0,
        };
        recount(&mut board);
        board
    }

    #[test]
    fn a_move_restatuses_the_card_and_its_undo_puts_it_back() {
        let mut board = board();
        let before = board.clone();
        assert_eq!(board.summary.points_done, 2.);
        let moved = move_card(&mut board, "1", 1, 0).unwrap();
        assert_eq!(position(&board, "1"), Some((1, 0)));
        let card = board.card("1").unwrap();
        assert_eq!(card.status.as_ref().unwrap().label, "Done");
        assert!(card.done);
        assert_eq!(board.summary.done, 2);
        assert_eq!(board.summary.points_done, 5.);
        assert!((board.summary.progress - 0.5).abs() < 0.001);
        revert(&mut board, moved);
        assert_eq!(board, before);
        // To "No status" and an unknown card or lane.
        move_card(&mut board, "2", 2, 9).unwrap();
        assert!(board.card("2").unwrap().status.is_none());
        assert!(move_card(&mut board, "nope", 0, 0).is_none());
        assert!(move_card(&mut board, "1", 7, 0).is_none());
    }

    #[test]
    fn cards_leave_for_the_backlog_and_come_back_in_a_lane() {
        let mut board = board();
        let taken = take_card(&mut board, "2").unwrap();
        assert_eq!((taken.lane, taken.index), (0, 1));
        assert_eq!(board.summary.cards, 2);
        put_card(&mut board, taken.card.clone(), 1, 0);
        assert!(board.card("2").unwrap().done);
        assert_eq!(board.summary.points_done, 7.);
        // An edit that changes the status moves the card.
        let mut edited = board.card("1").unwrap().clone();
        edited.status.as_mut().unwrap().label = "Done".into();
        replace_card(&mut board, edited);
        assert_eq!(position(&board, "1").map(|p| p.0), Some(1));
    }

    #[test]
    fn filters_search_ids_titles_people_and_labels() {
        let mut a = card("1234567890", "Fix login redirect", None);
        a.people = vec!["Ada".into()];
        a.people_ids = vec!["7".into()];
        a.priority = Some(Tag {
            label: "High".into(),
            color: None,
        });
        a.kind = vec!["Bug".into()];
        let b = card("42", "Export CSV", None);
        let mut f = Filters {
            query: "LOGIN".into(),
            ..Default::default()
        };
        assert!(f.matches(&a, None));
        assert!(!f.matches(&b, None));
        f.query = "#12345".into();
        assert!(f.matches(&a, None));
        f.query.clear();
        f.mine = true;
        assert!(f.matches(&a, Some("7")));
        assert!(!f.matches(&a, Some("8")));
        assert!(!f.matches(&a, None), "no account keeps nothing");
        f.mine = false;
        Filters::toggle(&mut f.people, "Ada");
        assert!(f.matches(&a, None) && !f.matches(&b, None));
        Filters::toggle(&mut f.people, "Ada");
        assert!(f.people.is_empty());
        f.priorities.insert("High".into());
        f.kinds.insert("Bug".into());
        assert!(f.matches(&a, None) && !f.matches(&b, None));
        assert_eq!(f.narrowing(), 2);
    }

    #[test]
    fn people_rows_and_initials() {
        let mut a = card("1", "a", None);
        a.people = vec!["Ada Lovelace".into(), "Team Core".into()];
        a.people_ids = vec!["7".into()];
        let mut b = card("2", "b", None);
        b.people = vec!["Ada Lovelace".into()];
        b.people_ids = vec!["7".into()];
        let c = card("3", "c", None);
        let cards = [a, b, c];
        let found = people(cards.iter());
        assert_eq!(found[0].name, "Ada Lovelace");
        assert_eq!(found[0].id.as_deref(), Some("7"));
        assert_eq!(found[0].cards, 2);
        assert_eq!(found[1].id, None, "a team has no user id");
        let rows = rows(cards.iter(), Swimlane::Assignee);
        let keys: Vec<&str> = rows.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["Ada Lovelace", UNASSIGNED]);
        assert_eq!(initials("Ada Lovelace"), "AL");
        assert_eq!(initials("ada b c"), "AC");
        assert_eq!(initials(""), "");
        assert_eq!(avatar_hue("Ada"), avatar_hue("Ada"));
    }

    #[test]
    fn lanes_reorder_hide_and_reset_by_title() {
        let lanes = vec![
            lane(Some("To do"), false, vec![]),
            lane(Some("Working on it"), false, vec![]),
            lane(Some("Review"), false, vec![]),
            lane(Some("Done"), true, vec![]),
            lane(None, false, vec![]),
        ];
        let titles =
            |ixs: Vec<usize>| -> Vec<&str> { ixs.into_iter().map(|i| lanes[i].title()).collect() };
        let mut layout = LaneLayout::default();
        assert_eq!(layout.shown(&lanes), [0, 1, 2, 3, 4], "monday's order");
        // Drag "Done" to the front, then "To do" one step right.
        layout.move_lane(&lanes, "Done", 0);
        assert_eq!(
            titles(layout.shown(&lanes)),
            ["Done", "To do", "Working on it", "Review", "No status"]
        );
        layout.move_lane(&lanes, "To do", 2);
        assert_eq!(
            titles(layout.shown(&lanes)),
            ["Done", "Working on it", "To do", "Review", "No status"]
        );
        // Hidden lanes leave the board and keep their place.
        layout.set_hidden("Working on it", true);
        assert_eq!(
            titles(layout.shown(&lanes)),
            ["Done", "To do", "Review", "No status"]
        );
        layout.move_lane(&lanes, "No status", 0);
        assert_eq!(
            titles(layout.shown(&lanes)),
            ["No status", "Done", "To do", "Review"]
        );
        layout.set_hidden("Working on it", false);
        assert_eq!(
            titles(layout.shown(&lanes)),
            ["No status", "Done", "Working on it", "To do", "Review"]
        );
        // A label the saved order never saw lands after monday's neighbour.
        let mut more = lanes.clone();
        more.insert(2, lane(Some("Blocked"), false, vec![]));
        let shown: Vec<&str> = layout
            .shown(&more)
            .into_iter()
            .map(|i| more[i].title())
            .collect();
        assert_eq!(
            shown,
            [
                "No status",
                "Done",
                "Working on it",
                "Blocked",
                "To do",
                "Review"
            ]
        );
        // Saved with the workspace, and reset to monday's order.
        let prefs = SprintPrefs {
            lanes: [("201".to_owned(), layout.clone())].into(),
            ..Default::default()
        };
        let back: SprintPrefs =
            serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
        assert_eq!(back, prefs);
        assert!(LaneLayout::default().is_empty());
        let old: SprintPrefs =
            serde_json::from_str(r#"{"swimlane":"none","backlog":true}"#).unwrap();
        assert!(old.lanes.is_empty() && old.pinned_views.is_empty());
    }

    #[test]
    fn a_pinned_view_opens_by_id_then_by_name() {
        let view = |id: &str, name: &str| BoardView {
            id: id.into(),
            name: name.into(),
            ..Default::default()
        };
        let views = vec![
            view("1", "Main table"),
            view("2", "My work"),
            view("3", "Kanban"),
        ];
        assert_eq!(default_view(&views, None), None, "All without a pin");
        let pin = PinnedView {
            id: "2".into(),
            name: "My work".into(),
        };
        assert_eq!(default_view(&views, Some(&pin)).unwrap().id, "2");
        // The next sprint's board: same names, new ids.
        let next = vec![view("11", "Main table"), view("12", "My work")];
        assert_eq!(default_view(&next, Some(&pin)).unwrap().id, "12");
        let gone = PinnedView {
            id: "9".into(),
            name: "Old".into(),
        };
        assert_eq!(default_view(&views, Some(&gone)), None);
    }

    #[test]
    fn arrows_walk_lanes_and_skip_empty_ones() {
        let cols = vec![
            vec!["a".to_owned(), "b".to_owned(), "c".to_owned()],
            vec![],
            vec!["d".to_owned()],
        ];
        assert_eq!(step(&cols, None, Step::Down).as_deref(), Some("a"));
        assert_eq!(step(&cols, Some("a"), Step::Down).as_deref(), Some("b"));
        assert_eq!(step(&cols, Some("c"), Step::Down).as_deref(), Some("c"));
        assert_eq!(step(&cols, Some("a"), Step::Up).as_deref(), Some("a"));
        assert_eq!(step(&cols, Some("c"), Step::Right).as_deref(), Some("d"));
        assert_eq!(step(&cols, Some("d"), Step::Left).as_deref(), Some("a"));
        assert_eq!(step(&cols, Some("d"), Step::Right).as_deref(), Some("d"));
        assert_eq!(step(&cols, Some("gone"), Step::Up).as_deref(), Some("a"));
    }

    #[test]
    fn labels_for_dates_and_points() {
        let day = |m, d| NaiveDate::from_ymd_opt(2026, m, d).unwrap();
        let sprint = Sprint {
            id: "1".into(),
            name: "Sprint 15".into(),
            board_id: "1".into(),
            number: Some(15),
            start: Some(day(12, 1)),
            end: Some(day(12, 15)),
            state: socode_core::integrations::sprint::SprintState::Active,
            goal: None,
        };
        assert_eq!(range_label(&sprint).as_deref(), Some("Dec 1 – Dec 15"));
        assert_eq!(days_left_label(11), "11 days left");
        assert_eq!(days_left_label(1), "Last day");
        assert_eq!(days_left_label(0), "Ended");
        assert_eq!(points_label(3.), "3");
        assert_eq!(points_label(2.5), "2.5");
    }
}
