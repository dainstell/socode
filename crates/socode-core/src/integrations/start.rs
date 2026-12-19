//! Starting work on a card: the Start dialog's remembered choices
//! ([`StartPrefs`]), what the UI must do ([`plan`] → [`StartPlan`]), the
//! chat's first message ([`start_prompt`]) and which chats work on which
//! card ([`CardLinks`]).
//!
//! Per-user state lives in the data dir, next to the board cache:
//! `integrations/monday-state/start.json` and `integrations/monday-state/links.json`,
//! outside the board cache so signing out does not forget them.
use super::{
    branch,
    sprint::{Card, Sprint},
    BoardRoles, BoardSchema, ItemDetail, Provider, Role, StatusKey, TrackerBinding,
};
use crate::worktree::{create::CreateRequest, meta::CreatedBy};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Kept beside the provider cache, not in it: signing out clears the cache
/// ([`super::Cache::clear`]) but keeps these.
fn state_path(data_dir: &Path, name: &str) -> PathBuf {
    data_dir
        .join("integrations")
        .join(format!("{}-state", Provider::Monday.id()))
        .join(name)
}

fn read<T: DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Where the card's chat goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChatTarget {
    #[default]
    NewChat,
    /// Added to a chat of the project that is already open.
    OpenChat,
}

/// The Start dialog's choices as the user last left them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StartPrefs {
    pub chat: ChatTarget,
    pub new_branch: bool,
    pub append_id: bool,
    pub worktree: bool,
    pub move_in_progress: bool,
    pub assign_me: bool,
    pub post_update: bool,
    /// The leading segments of the last branch name (`YCY/NewFeature`).
    pub name_prefix: String,
}

impl Default for StartPrefs {
    fn default() -> Self {
        Self {
            chat: ChatTarget::NewChat,
            new_branch: true,
            append_id: true,
            worktree: false,
            move_in_progress: true,
            assign_me: false,
            post_update: false,
            name_prefix: String::new(),
        }
    }
}

impl StartPrefs {
    pub fn path(data_dir: &Path) -> PathBuf {
        state_path(data_dir, "start.json")
    }

    /// The saved choices; the defaults when none are saved.
    pub fn load(data_dir: &Path) -> Self {
        read(&Self::path(data_dir))
    }

    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        write(&Self::path(data_dir), self)
    }
}

/// A chat working on a card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardLink {
    pub session_id: i64,
    pub project_path: String,
    /// The board the item was on when work started (write-back sets its
    /// status there).
    #[serde(default)]
    pub board_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<String>,
    /// Unix milliseconds.
    #[serde(default)]
    pub created_at: u64,
}

/// Item id → the chats working on it, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CardLinks {
    items: BTreeMap<String, Vec<CardLink>>,
}

impl CardLinks {
    pub fn path(data_dir: &Path) -> PathBuf {
        state_path(data_dir, "links.json")
    }

    pub fn load(data_dir: &Path) -> Self {
        read(&Self::path(data_dir))
    }

    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        write(&Self::path(data_dir), self)
    }

    /// Loads, adds `link` for `item` and saves.
    pub fn record(data_dir: &Path, item: &str, link: CardLink) -> Result<(), String> {
        let mut links = Self::load(data_dir);
        links.add(item, link);
        links.save(data_dir)
    }

    /// The chats working on `item` (the card shows "Continue" when any).
    pub fn links(&self, item: &str) -> &[CardLink] {
        self.items.get(item).map_or(&[], Vec::as_slice)
    }

    /// Adds `link`, replacing one for the same session.
    pub fn add(&mut self, item: &str, link: CardLink) {
        let links = self.items.entry(item.to_owned()).or_default();
        links.retain(|l| l.session_id != link.session_id);
        links.push(link);
    }

    /// Forgets `session`'s link to `item`; whether there was one.
    pub fn remove(&mut self, item: &str, session: i64) -> bool {
        let Some(links) = self.items.get_mut(item) else {
            return false;
        };
        let before = links.len();
        links.retain(|l| l.session_id != session);
        let removed = links.len() != before;
        if links.is_empty() {
            self.items.remove(item);
        }
        removed
    }

    /// Forgets every link of a deleted session; how many there were.
    pub fn remove_session(&mut self, session: i64) -> usize {
        let items: Vec<String> = self.items.keys().cloned().collect();
        items
            .iter()
            .filter(|item| self.remove(item, session))
            .count()
    }

    /// The items `session` works on.
    pub fn items_of(&self, session: i64) -> Vec<&str> {
        self.items
            .iter()
            .filter(|(_, links)| links.iter().any(|l| l.session_id == session))
            .map(|(item, _)| item.as_str())
            .collect()
    }

    /// The board `item` was on when work on it last started.
    pub fn board_of(&self, item: &str) -> Option<&str> {
        self.links(item)
            .iter()
            .rev()
            .map(|l| l.board_id.as_str())
            .find(|b| !b.is_empty())
    }
}

fn day(date: chrono::NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

/// The chat's first message: the card's title, link, status, people,
/// priority, points, dates, sprint, tags, description, subitems, the ten
/// newest updates (with replies) and files, as Markdown.
pub fn start_prompt(detail: &ItemDetail, card: Option<&Card>, sprint: Option<&Sprint>) -> String {
    let item = &detail.item;
    let mut out = format!(
        "# {} ({} item {})\n{}\n\n",
        item.title,
        item.provider.label(),
        item.id,
        item.url
    );
    let mut line = |label: &str, value: String| {
        if !value.trim().is_empty() {
            out.push_str(&format!("- {label}: {value}\n"));
        }
    };
    let status = card
        .and_then(|c| c.status.as_ref())
        .or_else(|| item.status(None))
        .map(|s| s.label.clone())
        .unwrap_or_default();
    line("Status", status);
    let people = match card {
        Some(card) => card.people.clone(),
        None => item
            .people
            .iter()
            .flat_map(|p| p.names.iter().cloned())
            .collect(),
    };
    line("People", people.join(", "));
    if let Some(card) = card {
        line(
            "Priority",
            card.priority
                .as_ref()
                .map(|p| p.label.clone())
                .unwrap_or_default(),
        );
        line(
            "Points",
            card.points.map(|p| format!("{p}")).unwrap_or_default(),
        );
        line("Start", card.start.map(day).unwrap_or_default());
        line("Due", card.due.map(day).unwrap_or_default());
        line("Type", card.kind.join(", "));
        line("Epic", card.epic.join(", "));
        line("Module", card.module.join(", "));
    }
    let sprint_text = match sprint {
        Some(sprint) => match (sprint.start, sprint.end) {
            (Some(start), Some(end)) => format!("{} ({} to {})", sprint.name, day(start), day(end)),
            _ => sprint.name.clone(),
        },
        None => card.and_then(|c| c.sprint_name.clone()).unwrap_or_default(),
    };
    line("Sprint", sprint_text);
    if let Some(goal) = sprint.and_then(|s| s.goal.as_deref()) {
        line("Sprint goal", goal.to_owned());
    }
    detail.push_sections(&mut out, 10);
    out
}

/// The dialog's choices for one start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartChoices {
    pub chat: ChatTarget,
    pub new_branch: bool,
    /// As typed, without the id (`YCY/NewFeature/mssp`).
    pub branch_name: String,
    pub append_id: bool,
    /// The branch to start from; the UI prefills
    /// [`crate::worktree::base::detect_default`]. `None`: the current commit.
    pub base: Option<String>,
    pub worktree: bool,
    pub move_in_progress: bool,
    pub assign_me: bool,
    pub post_update: bool,
}

impl StartChoices {
    /// The dialog's prefill for `card` from the remembered choices.
    pub fn prefill(prefs: &StartPrefs, card: &Card, base: Option<String>) -> Self {
        Self {
            chat: prefs.chat,
            new_branch: prefs.new_branch,
            branch_name: branch::suggest(&prefs.name_prefix, &card.title),
            append_id: prefs.append_id,
            base,
            worktree: prefs.worktree,
            move_in_progress: prefs.move_in_progress,
            assign_me: prefs.assign_me,
            post_update: prefs.post_update,
        }
    }

    /// The final branch name for the live preview, and its validation error.
    pub fn preview(&self, item: &str) -> (String, Result<(), String>) {
        let name = branch::branch_name(&self.branch_name, item, self.append_id);
        let valid = branch::validate(&name);
        (name, valid)
    }
}

/// What the plan is made from.
#[derive(Clone, Copy, Debug)]
pub struct StartContext<'a> {
    pub card: &'a Card,
    pub detail: &'a ItemDetail,
    pub sprint: Option<&'a Sprint>,
    /// The project's binding (its In progress label).
    pub binding: Option<&'a TrackerBinding>,
    /// The card's board's roles and schema (status and people columns, labels).
    pub roles: &'a BoardRoles,
    pub schema: Option<&'a BoardSchema>,
    /// The signed-in user's id.
    pub me: Option<&'a str>,
}

/// A column write the UI makes on the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusChange {
    pub column: String,
    pub label: String,
}

/// The people column's new value (the old people plus the user; the user
/// alone where an item has one assignee).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeopleChange {
    pub column: String,
    pub people: Vec<String>,
}

/// What the UI does to start, in order: make the branch (in a worktree
/// when `worktree_folder`), create or pick the chat, send `prompt`, record
/// a [`CardLink`] ([`StartPlan::link`]), make the tracker writes, and save
/// `prefs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartPlan {
    /// The tracker the card lives in.
    pub provider: Provider,
    pub item_id: String,
    pub board_id: String,
    pub chat: ChatTarget,
    /// The new branch's final name; `None` to stay on the current branch.
    pub branch: Option<String>,
    pub base: Option<String>,
    /// The worktree's folder name; `None` to branch in the checkout
    /// ([`crate::git::create_branch_from`]).
    pub worktree_folder: Option<String>,
    pub set_status: Option<StatusChange>,
    pub assign: Option<PeopleChange>,
    /// The "work started" update to post.
    pub update: Option<String>,
    pub prompt: String,
    /// The choices to remember ([`StartPrefs::save`]).
    pub prefs: StartPrefs,
}

impl StartPlan {
    /// The worktree request ([`crate::worktree::create::create`] or the
    /// progress-reporting path): the folder, the branch as given, the base.
    pub fn worktree_request(&self, cwd: &Path) -> Option<CreateRequest> {
        let folder = self.worktree_folder.as_deref()?;
        let branch = self.branch.clone()?;
        Some(CreateRequest {
            display_name: Some(branch.clone()),
            branch: Some(branch),
            base: self.base.clone(),
            created_by: CreatedBy::Dialog,
            ..CreateRequest::new(cwd, folder)
        })
    }

    /// The link to record once the chat exists.
    pub fn link(
        &self,
        session_id: i64,
        project_path: &Path,
        worktree_path: Option<&Path>,
    ) -> CardLink {
        CardLink {
            session_id,
            project_path: project_path.to_string_lossy().into_owned(),
            board_id: self.board_id.clone(),
            branch: self.branch.clone(),
            worktree_path: worktree_path.map(|p| p.to_string_lossy().into_owned()),
            created_at: crate::time::now_ms(),
        }
    }
}

/// The board's label for "In progress": the binding's, else a label named
/// like in progress / working on it.
fn in_progress_label(ctx: &StartContext, column: &str) -> Option<String> {
    if let Some(label) = ctx.binding.and_then(|b| b.label_for(StatusKey::InProgress)) {
        return Some(label.to_owned());
    }
    let options = ctx.schema?.status_options(column);
    ["in progress", "working on it", "doing", "in development"]
        .iter()
        .find_map(|want| {
            options
                .iter()
                .find(|o| super::roles::words(&o.label).join(" ") == *want)
        })
        .map(|o| o.label.clone())
}

/// Checks the choices and works out the steps. Errors are for the dialog.
pub fn plan(ctx: &StartContext, choices: &StartChoices) -> Result<StartPlan, String> {
    let card = ctx.card;
    let branch = if choices.new_branch {
        let (name, valid) = choices.preview(&card.id);
        valid?;
        Some(name)
    } else {
        None
    };
    if choices.worktree && branch.is_none() {
        return Err("A worktree needs a new branch.".into());
    }
    let worktree_folder = (choices.worktree)
        .then(|| {
            branch
                .as_deref()
                .map(|b| branch::worktree_folder(b, &card.id))
        })
        .flatten();
    let set_status = if choices.move_in_progress {
        let column = ctx.roles.get(Role::Status).map(str::to_owned);
        column.and_then(|column| {
            let label = in_progress_label(ctx, &column)?;
            let current = card.status.as_ref().map(|s| s.label.as_str());
            (current != Some(label.as_str())).then_some(StatusChange { column, label })
        })
    } else {
        None
    };
    let assign = match (choices.assign_me, ctx.me, ctx.roles.get(Role::People)) {
        (true, Some(me), Some(column)) if !card.people_ids.iter().any(|p| p == me) => {
            // One-assignee trackers take the user in place of whoever had it.
            let mut people = if card.provider.single_assignee() {
                Vec::new()
            } else {
                card.people_ids.clone()
            };
            people.push(me.to_owned());
            Some(PeopleChange {
                column: column.to_owned(),
                people,
            })
        }
        _ => None,
    };
    let update = choices.post_update.then(|| match &branch {
        Some(branch) => format!("Started working on this in SOCode, on branch `{branch}`."),
        None => "Started working on this in SOCode.".to_owned(),
    });
    let mut prompt = start_prompt(ctx.detail, Some(card), ctx.sprint);
    if let Some(branch) = &branch {
        prompt.push_str(&format!(
            "\nThis work happens on the git branch `{branch}`.\n"
        ));
    }
    let prefs = StartPrefs {
        chat: choices.chat,
        new_branch: choices.new_branch,
        append_id: choices.append_id,
        worktree: choices.worktree,
        move_in_progress: choices.move_in_progress,
        assign_me: choices.assign_me,
        post_update: choices.post_update,
        name_prefix: if choices.new_branch {
            branch::remembered_prefix(&choices.branch_name)
        } else {
            String::new()
        },
    };
    Ok(StartPlan {
        provider: card.provider,
        item_id: card.id.clone(),
        board_id: card.board_id.clone(),
        chat: choices.chat,
        branch,
        base: choices.base.clone().filter(|b| !b.trim().is_empty()),
        worktree_folder,
        set_status,
        assign,
        update,
        prompt,
        prefs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrations::{
        sprint::SprintState, Column, Comment, FileRef, PeopleCell, StatusCell, StatusOption,
        SubItem, WorkItem,
    };
    use chrono::NaiveDate;

    fn card() -> Card {
        Card {
            provider: Provider::Monday,
            id: "1234567890".into(),
            board_id: "s15".into(),
            title: "MSSP tenant list".into(),
            url: "https://x.monday.com/boards/s15/pulses/1234567890".into(),
            group: None,
            status: Some(StatusCell {
                column: "status".into(),
                label: "Open".into(),
                color: None,
            }),
            done: false,
            priority: Some(crate::integrations::sprint::Tag {
                label: "High".into(),
                color: None,
            }),
            people: vec!["Zoë".into()],
            people_ids: vec!["8".into()],
            points: Some(3.0),
            start: None,
            due: NaiveDate::from_ymd_opt(2026, 12, 10),
            kind: vec!["Feature".into()],
            epic: vec![],
            module: vec!["MSSP".into()],
            sprint_ids: vec![],
            sprint_name: None,
            subitems: 1,
            updated_at: None,
            number: None,
        }
    }

    fn detail() -> ItemDetail {
        ItemDetail {
            item: WorkItem {
                provider: Provider::Monday,
                id: "1234567890".into(),
                board_id: "s15".into(),
                title: "MSSP tenant list".into(),
                url: "https://x.monday.com/boards/s15/pulses/1234567890".into(),
                group: None,
                statuses: vec![],
                people: vec![PeopleCell {
                    column: "assignee".into(),
                    people: vec!["8".into()],
                    names: vec!["Zoë".into()],
                }],
                updated_at: None,
                cells: vec![],
            },
            description: "List tenants with their plans.".into(),
            comments: vec![Comment {
                author: "Ali".into(),
                body: "Use the new endpoint".into(),
                created_at: None,
                id: "u1".into(),
                replies: vec![Comment {
                    author: "Zoë".into(),
                    body: "Done in API".into(),
                    created_at: None,
                    id: "u2".into(),
                    replies: vec![],
                }],
            }],
            subitems: vec![SubItem {
                id: "9".into(),
                title: "Paging".into(),
                status: Some("Working on it".into()),
            }],
            files: vec![FileRef {
                name: "mock.png".into(),
                url: "https://files/mock.png".into(),
            }],
        }
    }

    fn sprint() -> Sprint {
        Sprint {
            id: "s15".into(),
            name: "Sprint 15 (01/12 - 15/12)".into(),
            board_id: "s15".into(),
            number: Some(15),
            start: NaiveDate::from_ymd_opt(2026, 12, 1),
            end: NaiveDate::from_ymd_opt(2026, 12, 15),
            state: SprintState::Active,
            goal: None,
        }
    }

    fn schema() -> BoardSchema {
        let option = |label: &str| StatusOption {
            label: label.into(),
            color: None,
            done: false,
        };
        BoardSchema {
            id: "s15".into(),
            columns: vec![
                Column {
                    id: "status".into(),
                    title: "Status".into(),
                    kind: "status".into(),
                },
                Column {
                    id: "assignee".into(),
                    title: "Assignee".into(),
                    kind: "people".into(),
                },
            ],
            statuses: vec![(
                "status".into(),
                vec![option("Open"), option("in progress"), option("Done")],
            )],
            ..Default::default()
        }
    }

    #[test]
    fn the_prompt_carries_the_whole_card() {
        let prompt = start_prompt(&detail(), Some(&card()), Some(&sprint()));
        assert!(prompt.starts_with(
            "# MSSP tenant list (monday.com item 1234567890)\nhttps://x.monday.com/boards/s15/pulses/1234567890\n"
        ));
        for part in [
            "- Status: Open",
            "- People: Zoë",
            "- Priority: High",
            "- Points: 3",
            "- Due: 2026-12-10",
            "- Type: Feature",
            "- Module: MSSP",
            "- Sprint: Sprint 15 (01/12 - 15/12) (2026-12-01 to 2026-12-15)",
            "## Description\nList tenants",
            "## Subitems\n- Paging (Working on it)",
            "- Ali: Use the new endpoint\n  - Zoë: Done in API",
            "## Files\n- [mock.png](https://files/mock.png)",
        ] {
            assert!(prompt.contains(part), "{part:?} missing from\n{prompt}");
        }
        assert!(!prompt.contains("Epic"));
    }

    #[test]
    fn a_plan_names_the_branch_worktree_and_card_writes() {
        let (card, detail, schema) = (card(), detail(), schema());
        let roles = BoardRoles::detect(&schema);
        let ctx = StartContext {
            card: &card,
            detail: &detail,
            sprint: None,
            binding: None,
            roles: &roles,
            schema: Some(&schema),
            me: Some("7"),
        };
        let prefs = StartPrefs {
            name_prefix: "YCY/NewFeature".into(),
            ..Default::default()
        };
        let mut choices = StartChoices::prefill(&prefs, &card, Some("origin/main".into()));
        assert_eq!(choices.branch_name, "YCY/NewFeature/MSSPTenantList");
        choices.branch_name = "YCY/NewFeature/mssp".into();
        choices.worktree = true;
        choices.assign_me = true;
        choices.post_update = true;
        let plan = plan(&ctx, &choices).unwrap();
        assert_eq!(
            plan.branch.as_deref(),
            Some("YCY/NewFeature/mssp/#1234567890")
        );
        assert_eq!(
            plan.worktree_folder.as_deref(),
            Some("YCY-NewFeature-mssp-1234567890")
        );
        assert_eq!(plan.base.as_deref(), Some("origin/main"));
        assert_eq!(
            plan.set_status,
            Some(StatusChange {
                column: "status".into(),
                label: "in progress".into()
            })
        );
        assert_eq!(plan.assign.as_ref().unwrap().people, ["8", "7"]);
        assert!(plan
            .update
            .as_ref()
            .unwrap()
            .contains("YCY/NewFeature/mssp/#1234567890"));
        assert!(plan
            .prompt
            .contains("git branch `YCY/NewFeature/mssp/#1234567890`"));
        assert_eq!(plan.prefs.name_prefix, "YCY/NewFeature");
        assert!(plan.prefs.worktree);
        let request = plan.worktree_request(Path::new("/repo")).unwrap();
        assert_eq!(request.name, "YCY-NewFeature-mssp-1234567890");
        assert_eq!(
            request.branch.as_deref(),
            Some("YCY/NewFeature/mssp/#1234567890")
        );
        let link = plan.link(42, Path::new("/repo"), None);
        assert_eq!((link.session_id, link.board_id.as_str()), (42, "s15"));

        // The binding's label wins; a bad name or a worktree without a branch is refused.
        let mut binding = TrackerBinding::default();
        binding
            .status_map
            .insert(StatusKey::InProgress, "Working on it".into());
        let with_binding = StartContext {
            binding: Some(&binding),
            ..ctx
        };
        choices.worktree = false;
        assert_eq!(
            plan_label(&with_binding, &choices),
            Some("Working on it".into())
        );
        choices.branch_name = "bad name".into();
        assert!(super::plan(&ctx, &choices).is_err());
        choices.new_branch = false;
        choices.worktree = true;
        assert_eq!(
            super::plan(&ctx, &choices).unwrap_err(),
            "A worktree needs a new branch."
        );
    }

    fn plan_label(ctx: &StartContext, choices: &StartChoices) -> Option<String> {
        plan(ctx, choices).unwrap().set_status.map(|s| s.label)
    }

    #[test]
    fn prefs_and_links_persist_in_the_data_dir() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(StartPrefs::load(dir.path()), StartPrefs::default());
        assert!(StartPrefs::default().new_branch && StartPrefs::default().append_id);
        let prefs = StartPrefs {
            worktree: true,
            name_prefix: "YCY".into(),
            ..Default::default()
        };
        prefs.save(dir.path()).unwrap();
        assert!(dir
            .path()
            .join("integrations/monday-state/start.json")
            .is_file());
        assert_eq!(StartPrefs::load(dir.path()), prefs);

        let link = |session: i64, board: &str| CardLink {
            session_id: session,
            project_path: "/repo".into(),
            board_id: board.into(),
            branch: Some("a/#1".into()),
            worktree_path: None,
            created_at: 1,
        };
        CardLinks::record(dir.path(), "1", link(10, "s14")).unwrap();
        CardLinks::record(dir.path(), "1", link(11, "s15")).unwrap();
        CardLinks::record(dir.path(), "1", link(10, "s14")).unwrap();
        CardLinks::record(dir.path(), "2", link(10, "s15")).unwrap();
        // Signing out clears the board cache, not this.
        crate::integrations::Cache::new(dir.path(), Provider::Monday).clear();
        assert_eq!(StartPrefs::load(dir.path()), prefs);
        let mut links = CardLinks::load(dir.path());
        assert!(dir
            .path()
            .join("integrations/monday-state/links.json")
            .is_file());
        let sessions: Vec<_> = links.links("1").iter().map(|l| l.session_id).collect();
        assert_eq!(sessions, [11, 10]);
        assert_eq!(links.board_of("1"), Some("s14"));
        assert_eq!(links.items_of(10), ["1", "2"]);
        assert!(links.remove("1", 11));
        assert!(!links.remove("1", 11));
        assert_eq!(links.remove_session(10), 2);
        assert!(links.links("1").is_empty() && links.links("2").is_empty());
        assert_eq!(links.board_of("3"), None);
    }
}
