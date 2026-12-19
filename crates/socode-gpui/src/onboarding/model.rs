//! What the onboarding works on, apart from how it is drawn: a snapshot of
//! what is saved when it opens ([`Saved`]), the choices made since
//! ([`Draft`]), and the differences between the two ([`Change`]), which is
//! all that Done applies. Nothing here touches the app; the shell applies
//! the changes (`shell/onboard.rs`).
use crate::settings::{Preferences, SIDEBAR_APPS, SidebarPlace};
use socode_core::code::run::{ProjectRuns, RunConfig};
use socode_core::db::source::DataSource;
use socode_core::files::path_key;
use socode_core::project_scan::{FoundDatabase, Missing, Scan, SuggestedGroup, Suggestion};
use std::collections::BTreeMap;

/// How the onboarding was opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// A fresh install: every step, nothing saved yet.
    First,
    /// "Onboard: set up SOCode": every step, starting from what is saved.
    Again,
    /// "Onboard: set up <project>": the project's setup alone.
    Project(String),
}

impl Mode {
    pub(crate) fn again(&self) -> bool {
        !matches!(self, Mode::First)
    }
}

/// The steps, in rail order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Welcome,
    Appearance,
    Agents,
    Performance,
    Projects,
    Setup,
    Connections,
    Layout,
    Done,
}

impl Step {
    pub(crate) const ALL: [Step; 9] = [
        Step::Welcome,
        Step::Appearance,
        Step::Agents,
        Step::Performance,
        Step::Projects,
        Step::Setup,
        Step::Connections,
        Step::Layout,
        Step::Done,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Step::Welcome => "Welcome",
            Step::Appearance => "Appearance",
            Step::Agents => "Agents",
            Step::Performance => "Performance",
            Step::Projects => "Projects",
            Step::Setup => "Project setup",
            Step::Connections => "Connections",
            Step::Layout => "Layout",
            Step::Done => "Done",
        }
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            Step::Welcome => "welcome",
            Step::Appearance => "appearance",
            Step::Agents => "agents",
            Step::Performance => "performance",
            Step::Projects => "projects",
            Step::Setup => "setup",
            Step::Connections => "connections",
            Step::Layout => "layout",
            Step::Done => "done",
        }
    }

    /// The steps a mode shows.
    pub(crate) fn of(mode: &Mode) -> Vec<Step> {
        match mode {
            Mode::Project(_) => vec![Step::Setup, Step::Done],
            _ => Step::ALL.to_vec(),
        }
    }
}

/// The look the Appearance step edits; applied to the app as it is picked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Appearance {
    /// `system`, `dark` or `light` (`Preferences::theme`).
    pub mode: String,
    /// A palette id (`Preferences::workspace_theme`).
    pub theme: String,
    pub scale: u32,
    /// The chat background photo (`Preferences::chat_background`).
    pub photo: Option<String>,
}

impl Appearance {
    pub(crate) fn of(prefs: &Preferences) -> Self {
        Self {
            mode: prefs.theme.clone(),
            theme: prefs.workspace_theme.clone(),
            scale: prefs.ui_scale,
            photo: prefs.chat_background.clone(),
        }
    }

    /// Writes this look into `prefs`, touching only what differs, so an
    /// unchanged look leaves `prefs` exactly as it was.
    pub(crate) fn apply(&self, prefs: &mut Preferences) {
        if prefs.theme != self.mode {
            prefs.theme = self.mode.clone();
        }
        if prefs.workspace_theme != self.theme {
            prefs.apply_workspace_theme(self.theme.clone());
        }
        if prefs.ui_scale != self.scale {
            prefs.ui_scale = self.scale;
        }
        if prefs.chat_background != self.photo {
            prefs.chat_background = self.photo.clone();
        }
    }
}

/// What is saved when the onboarding opens.
#[derive(Clone, Debug, Default)]
pub(crate) struct Saved {
    pub prefs: Preferences,
    /// The sidebar's projects, without Chats.
    pub projects: Vec<String>,
    pub runs: BTreeMap<String, ProjectRuns>,
    pub sources: Vec<DataSource>,
    pub browser: bool,
}

/// A folder the Projects step offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub path: String,
    pub name: String,
    /// Bundled file icon keys of what it is made of, most telling first.
    pub techs: Vec<String>,
    /// Where it was found: "In the sidebar", "~/Dev", "Recent".
    pub note: String,
    pub ticked: bool,
}

/// A suggested action of a project, and what becomes of it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ActionPick {
    pub suggestion: Suggestion,
    pub ticked: bool,
    /// One of the project's saved actions runs the same command already.
    pub saved: bool,
}

/// One technology's suggestions, as the step lists them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TechPicks {
    pub name: String,
    pub icon: String,
    pub folder: String,
    pub actions: Vec<ActionPick>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GroupPick {
    pub group: SuggestedGroup,
    pub ticked: bool,
    pub saved: bool,
}

/// A database the project points at, and what becomes of it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DbPick {
    pub found: FoundDatabase,
    pub ticked: bool,
    /// Already one of the saved data sources.
    pub saved: bool,
}

impl DbPick {
    /// "localhost:5432", or the tunnel it goes through.
    pub(crate) fn place(&self) -> String {
        let source = &self.found.source;
        if !source.uri.is_empty() {
            return source.uri.clone();
        }
        format!("{}:{}", source.host, source.port)
    }
}

/// One project's Actions and Databases.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Setup {
    /// False until its scan has answered.
    pub scanned: bool,
    pub techs: Vec<TechPicks>,
    pub groups: Vec<GroupPick>,
    pub databases: Vec<DbPick>,
}

impl Setup {
    /// The picks for `scan`, against what `runs` and `sources` hold: saved
    /// ones are marked and left alone. On a first launch (`fresh`) the
    /// others start ticked when the scan is sure of them; a re-run starts
    /// from what is saved, so nothing new is ticked until the user ticks it.
    pub(crate) fn from_scan(
        project: &str,
        scan: Scan,
        runs: Option<&ProjectRuns>,
        sources: &[DataSource],
        fresh: bool,
    ) -> Self {
        let saved_action = |s: &Suggestion| {
            runs.is_some_and(|runs| {
                runs.configs.iter().any(|c| {
                    c.command.trim() == s.command.trim() && c.cwd.trim() == s.folder.trim()
                })
            })
        };
        let techs = (scan.technologies.into_iter())
            .filter(|t| !t.suggestions.is_empty())
            .map(|t| TechPicks {
                name: t.name,
                icon: t.icon,
                folder: t.folder,
                actions: (t.suggestions.into_iter())
                    .map(|suggestion| {
                        let saved = saved_action(&suggestion);
                        ActionPick {
                            ticked: fresh && suggestion.sure && !saved,
                            saved,
                            suggestion,
                        }
                    })
                    .collect(),
            })
            .collect();
        let groups = (scan.groups.into_iter())
            .map(|group| {
                let saved =
                    runs.is_some_and(|runs| runs.groups.iter().any(|g| g.name == group.name));
                GroupPick {
                    ticked: fresh && !saved,
                    saved,
                    group,
                }
            })
            .collect();
        // The project's saved sources first, as Saved; then what was found.
        let key = path_key(project);
        let mut databases: Vec<DbPick> = (sources.iter())
            .filter(|s| s.projects.iter().any(|p| path_key(p) == key))
            .map(|source| DbPick {
                found: FoundDatabase {
                    source: source.clone(),
                    password: None,
                    origin: "Saved data source".into(),
                    missing: Vec::new(),
                },
                ticked: true,
                saved: true,
            })
            .collect();
        databases.extend(scan.databases.into_iter().map(|found| {
            let saved = sources.iter().any(|s| s.same_connection(&found.source));
            DbPick {
                ticked: fresh && !saved,
                saved,
                found,
            }
        }));
        Self {
            scanned: true,
            techs,
            groups,
            databases,
        }
    }
}

/// The browser profile to bring over at Done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BrowserPick {
    /// "Chrome · Work", as shown.
    pub label: String,
    pub browser: socode_core::browser::import::SourceBrowser,
    pub folder: String,
}

/// The choices made so far.
#[derive(Clone, Debug)]
pub(crate) struct Draft {
    pub appearance: Appearance,
    pub default_agent: Option<String>,
    pub candidates: Vec<Candidate>,
    /// By project path.
    pub setups: BTreeMap<String, Setup>,
    /// Each sidebar app's place, in `SIDEBAR_APPS` order.
    pub places: Vec<(String, SidebarPlace)>,
    /// Browser on the mode bar.
    pub browser: bool,
    pub notifications: bool,
    pub connect_monday: bool,
    pub import_browser: Option<BrowserPick>,
    /// Agents kept running between turns (`Preferences::idle_agents`).
    pub idle_agents: u32,
    /// Minutes an idle agent waits; 0 is never
    /// (`Preferences::idle_agent_minutes`).
    pub idle_agent_minutes: u32,
}

impl Draft {
    /// Everything as it is saved now: running Done straight away changes
    /// nothing. Saved projects come ticked.
    pub(crate) fn from_saved(saved: &Saved) -> Self {
        Self {
            appearance: Appearance::of(&saved.prefs),
            default_agent: saved.prefs.default_provider.clone(),
            candidates: (saved.projects.iter())
                .map(|path| Candidate {
                    path: path.clone(),
                    name: crate::workspace::project_name(path),
                    techs: Vec::new(),
                    note: "In the sidebar".into(),
                    ticked: true,
                })
                .collect(),
            setups: BTreeMap::new(),
            places: places_of(&saved.prefs),
            browser: saved.browser,
            notifications: saved.prefs.notifications,
            connect_monday: false,
            import_browser: None,
            idle_agents: saved.prefs.idle_agents,
            idle_agent_minutes: saved.prefs.idle_agent_minutes,
        }
    }

    /// The ticked projects, in list order.
    pub(crate) fn chosen(&self) -> Vec<&Candidate> {
        self.candidates.iter().filter(|c| c.ticked).collect()
    }

    /// Adds folders the step found, after those listed; one already listed
    /// keeps its tick and gains what is known about it.
    pub(crate) fn offer(&mut self, found: Vec<Candidate>) {
        for candidate in found {
            let key = path_key(&candidate.path);
            match (self.candidates.iter_mut()).find(|c| path_key(&c.path) == key) {
                Some(known) => {
                    if known.techs.is_empty() {
                        known.techs = candidate.techs;
                    }
                }
                None => self.candidates.push(candidate),
            }
        }
    }

    pub(crate) fn place(&self, app: &str) -> SidebarPlace {
        (self.places.iter())
            .find(|(id, _)| id == app)
            .map_or(SidebarPlace::Menu, |(_, place)| *place)
    }

    pub(crate) fn set_place(&mut self, app: &str, place: SidebarPlace) {
        if let Some(slot) = self.places.iter_mut().find(|(id, _)| id == app) {
            slot.1 = place;
        }
    }
}

/// Each sidebar app's place in `prefs`, in `SIDEBAR_APPS` order.
pub(crate) fn places_of(prefs: &Preferences) -> Vec<(String, SidebarPlace)> {
    SIDEBAR_APPS
        .iter()
        .map(|&(app, ..)| (app.to_owned(), prefs.sidebar_place(app)))
        .collect()
}

/// One difference Done applies.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Change {
    AddProject(String),
    /// Out of the sidebar; its sessions stay.
    RemoveProject(String),
    AddAction {
        project: String,
        config: Box<RunConfig>,
    },
    AddGroup {
        project: String,
        group: SuggestedGroup,
    },
    AddDatabase {
        project: String,
        source: Box<DataSource>,
        password: Option<String>,
        /// What it still lacks, to say so.
        missing: Vec<Missing>,
    },
    Mode(String),
    Theme {
        from: String,
        to: String,
    },
    Scale(u32),
    Photo(Option<String>),
    DefaultAgent(String),
    Place {
        app: String,
        to: SidebarPlace,
    },
    Browser(bool),
    Notifications(bool),
    ConnectMonday,
    ImportBrowser(BrowserPick),
    /// Agents kept ready between turns.
    IdleAgents(u32),
    /// Minutes an idle agent waits; 0 is never.
    IdleTimeout(u32),
}

fn theme_label(id: &str) -> String {
    crate::settings::theme_options()
        .into_iter()
        .find(|(theme, ..)| theme == id)
        .map_or_else(|| id.to_owned(), |(_, label, ..)| label)
}

fn place_label(place: SidebarPlace) -> &'static str {
    match place {
        SidebarPlace::Top => "the sidebar",
        SidebarPlace::Projects => "each project",
        SidebarPlace::Menu => "the More menu",
    }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

impl Change {
    /// The icon and the line Done lists it with.
    pub(crate) fn line(&self) -> (&'static str, String) {
        let name = |path: &str| crate::workspace::project_name(path);
        match self {
            Change::AddProject(path) => (
                "add-01",
                format!("Add project {} to the sidebar", name(path)),
            ),
            Change::RemoveProject(path) => (
                "minus-sign",
                format!(
                    "Take project {} out of the sidebar; its sessions are kept",
                    name(path)
                ),
            ),
            Change::AddAction { project, config } => (
                "add-01",
                format!("Add action {} to {}", config.label(), name(project)),
            ),
            Change::AddGroup { project, group } => (
                "add-01",
                format!("Add group {} to {}", group.name, name(project)),
            ),
            Change::AddDatabase {
                project,
                source,
                missing,
                ..
            } => {
                let mut line = format!("Add database {} to {}", source.name, name(project));
                if !missing.is_empty() {
                    let missing: Vec<&str> = missing.iter().map(|m| m.label()).collect();
                    line.push_str(&format!(" ({} missing)", missing.join(", ")));
                }
                ("add-01", line)
            }
            Change::Mode(mode) => ("pencil-edit-02", format!("Mode: {}", capitalized(mode))),
            Change::Theme { from, to } => (
                "pencil-edit-02",
                format!("Theme: {} → {}", theme_label(from), theme_label(to)),
            ),
            Change::Scale(scale) => ("pencil-edit-02", format!("Interface size: {scale}%")),
            Change::Photo(Some(_)) => ("pencil-edit-02", "Your photo behind chats".into()),
            Change::Photo(None) => ("pencil-edit-02", "No photo behind chats".into()),
            Change::DefaultAgent(id) => (
                "pencil-edit-02",
                format!(
                    "New sessions use {}",
                    socode_core::provider::Kind::from_id(id).label()
                ),
            ),
            Change::Place { app, to } => {
                let label = SIDEBAR_APPS
                    .iter()
                    .find(|(id, ..)| id == app)
                    .map_or(app.as_str(), |(_, label, ..)| label);
                (
                    "pencil-edit-02",
                    format!("{label} moves to {}", place_label(*to)),
                )
            }
            Change::Browser(true) => ("pencil-edit-02", "Browser on the mode bar".into()),
            Change::Browser(false) => ("pencil-edit-02", "Browser turned off".into()),
            Change::Notifications(on) => (
                "pencil-edit-02",
                format!("Notifications {}", if *on { "on" } else { "off" }),
            ),
            Change::ConnectMonday => ("add-01", "Connect monday.com".into()),
            Change::ImportBrowser(pick) => ("add-01", format!("Bring over {}", pick.label)),
            Change::IdleAgents(0) => (
                "pencil-edit-02",
                "No agents kept ready: every turn starts its agent".into(),
            ),
            Change::IdleAgents(agents) => (
                "pencil-edit-02",
                format!(
                    "Keep {} ready between turns",
                    crate::settings::idle_agents_label(*agents)
                ),
            ),
            Change::IdleTimeout(0) => (
                "pencil-edit-02",
                "Idle agents wait for their next turn without a time limit".into(),
            ),
            Change::IdleTimeout(minutes) => (
                "pencil-edit-02",
                format!(
                    "Idle agents stop after {}",
                    crate::settings::idle_timeout_label(*minutes)
                ),
            ),
        }
    }

    /// The project a project-only run may change.
    fn project(&self) -> Option<&str> {
        match self {
            Change::AddAction { project, .. }
            | Change::AddGroup { project, .. }
            | Change::AddDatabase { project, .. } => Some(project),
            _ => None,
        }
    }
}

/// What a project's setup adds.
fn setup_changes(project: &str, setup: &Setup, changes: &mut Vec<Change>) {
    for tech in &setup.techs {
        for pick in tech.actions.iter().filter(|p| p.ticked && !p.saved) {
            let s = &pick.suggestion;
            changes.push(Change::AddAction {
                project: project.to_owned(),
                config: Box::new(RunConfig {
                    name: s.name.clone(),
                    command: s.command.clone(),
                    cwd: s.folder.clone(),
                    env: s.env.clone(),
                    icon: s.icon.clone(),
                    shell: true,
                    ready: s.ready,
                    ..RunConfig::default()
                }),
            });
        }
    }
    for pick in setup.groups.iter().filter(|p| p.ticked && !p.saved) {
        changes.push(Change::AddGroup {
            project: project.to_owned(),
            group: pick.group.clone(),
        });
    }
    for pick in setup.databases.iter().filter(|p| p.ticked && !p.saved) {
        let mut source = pick.found.source.clone();
        // Passwords always go to the Keychain.
        source.save_password = true;
        if source.id.is_empty() {
            source.id = DataSource::new(String::new()).id;
        }
        // Found in the project's files: it belongs to the project. One from
        // the shell's set-up serves every project.
        if source.projects.is_empty() && !pick.found.origin.starts_with('~') {
            source.projects = vec![project.to_owned()];
        }
        changes.push(Change::AddDatabase {
            project: project.to_owned(),
            source: Box::new(source),
            password: pick.found.password.clone(),
            missing: pick.found.missing.clone(),
        });
    }
}

/// The differences between what is saved and what was chosen, in the order
/// Done lists them. Empty when nothing was changed.
pub(crate) fn changes(mode: &Mode, saved: &Saved, draft: &Draft) -> Vec<Change> {
    let mut changes = Vec::new();
    if let Mode::Project(project) = mode {
        if let Some(setup) = draft.setups.get(project) {
            setup_changes(project, setup, &mut changes);
        }
        return changes;
    }
    let listed = |path: &str| {
        let key = path_key(path);
        saved.projects.iter().any(|p| path_key(p) == key)
    };
    for candidate in &draft.candidates {
        if candidate.ticked && !listed(&candidate.path) {
            changes.push(Change::AddProject(candidate.path.clone()));
        }
    }
    for project in &saved.projects {
        let key = path_key(project);
        let kept = (draft.candidates.iter()).any(|c| c.ticked && path_key(&c.path) == key);
        if !kept {
            changes.push(Change::RemoveProject(project.clone()));
        }
    }
    for candidate in draft.chosen() {
        if let Some(setup) = draft.setups.get(&candidate.path) {
            setup_changes(&candidate.path, setup, &mut changes);
        }
    }
    let was = Appearance::of(&saved.prefs);
    let now = &draft.appearance;
    if was.mode != now.mode {
        changes.push(Change::Mode(now.mode.clone()));
    }
    if was.theme != now.theme {
        changes.push(Change::Theme {
            from: was.theme.clone(),
            to: now.theme.clone(),
        });
    }
    if was.scale != now.scale {
        changes.push(Change::Scale(now.scale));
    }
    if was.photo != now.photo {
        changes.push(Change::Photo(now.photo.clone()));
    }
    if let Some(agent) = &draft.default_agent
        && saved.prefs.default_provider.as_ref() != Some(agent)
    {
        changes.push(Change::DefaultAgent(agent.clone()));
    }
    for (app, place) in &draft.places {
        if saved.prefs.sidebar_place(app) != *place {
            changes.push(Change::Place {
                app: app.clone(),
                to: *place,
            });
        }
    }
    if draft.browser != saved.browser {
        changes.push(Change::Browser(draft.browser));
    }
    if draft.notifications != saved.prefs.notifications {
        changes.push(Change::Notifications(draft.notifications));
    }
    if draft.idle_agents != saved.prefs.idle_agents {
        changes.push(Change::IdleAgents(draft.idle_agents));
    }
    if draft.idle_agent_minutes != saved.prefs.idle_agent_minutes {
        changes.push(Change::IdleTimeout(draft.idle_agent_minutes));
    }
    if draft.connect_monday {
        changes.push(Change::ConnectMonday);
    }
    if let Some(pick) = &draft.import_browser {
        changes.push(Change::ImportBrowser(pick.clone()));
    }
    // A project-only change for a project that is not kept would be lost.
    changes.retain(|change| {
        change.project().is_none_or(|project| {
            let key = path_key(project);
            draft
                .chosen()
                .iter()
                .any(|candidate| path_key(&candidate.path) == key)
        })
    });
    changes
}

/// What is left as it was, for the line under a re-run's changes:
/// "14 actions, 1 group and 2 databases unchanged".
pub(crate) fn unchanged(saved: &Saved, draft: &Draft) -> String {
    let kept: Vec<&String> = (saved.projects.iter())
        .filter(|p| {
            let key = path_key(p);
            (draft.candidates.iter()).any(|c| c.ticked && path_key(&c.path) == key)
        })
        .collect();
    let (mut actions, mut groups) = (0, 0);
    for project in &kept {
        if let Some(runs) = saved.runs.get(*project) {
            actions += runs.configs.len();
            groups += runs.groups.len();
        }
    }
    let databases = saved.sources.len();
    let count =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    format!(
        "{}, {}, {} and your sessions unchanged",
        count(actions, "action", "actions"),
        count(groups, "group", "groups"),
        count(databases, "database", "databases"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved_with(projects: &[&str]) -> Saved {
        Saved {
            prefs: Preferences::fresh_install(),
            projects: projects.iter().map(|p| p.to_string()).collect(),
            browser: true,
            ..Saved::default()
        }
    }

    #[test]
    fn onboard_rerun_from_what_is_saved_changes_nothing() {
        let saved = saved_with(&["/work/a", "/work/b"]);
        let draft = Draft::from_saved(&saved);
        assert!(changes(&Mode::Again, &saved, &draft).is_empty());
        // The same look written back leaves the preferences as they were.
        let mut prefs = saved.prefs.clone();
        draft.appearance.apply(&mut prefs);
        assert_eq!(prefs, saved.prefs);
    }

    #[test]
    fn onboard_rerun_lists_an_added_and_a_removed_project() {
        let saved = saved_with(&["/work/a", "/work/b"]);
        let mut draft = Draft::from_saved(&saved);
        draft.offer(vec![Candidate {
            path: "/work/c".into(),
            name: "c".into(),
            techs: vec![],
            note: "~/Dev".into(),
            ticked: true,
        }]);
        draft.candidates[1].ticked = false;
        let changes = changes(&Mode::Again, &saved, &draft);
        assert_eq!(
            changes,
            vec![
                Change::AddProject("/work/c".into()),
                Change::RemoveProject("/work/b".into()),
            ]
        );
        assert_eq!(changes[0].line().1, "Add project c to the sidebar");
    }

    #[test]
    fn onboard_lists_the_performance_choices_it_changes() {
        let saved = saved_with(&[]);
        let mut draft = Draft::from_saved(&saved);
        assert_eq!(draft.idle_agents, saved.prefs.idle_agents);
        assert_eq!(draft.idle_agent_minutes, saved.prefs.idle_agent_minutes);
        draft.idle_agents = 10;
        draft.idle_agent_minutes = 0;
        let changes = changes(&Mode::Again, &saved, &draft);
        assert_eq!(
            changes,
            vec![Change::IdleAgents(10), Change::IdleTimeout(0)]
        );
        assert_eq!(changes[0].line().1, "Keep 10 agents ready between turns");
        assert_eq!(
            changes[1].line().1,
            "Idle agents wait for their next turn without a time limit"
        );
        assert_eq!(
            Change::IdleTimeout(60).line().1,
            "Idle agents stop after 1 hour"
        );
    }

    #[test]
    fn onboard_saved_actions_and_sources_are_not_added_again() {
        let mut runs = ProjectRuns::default();
        runs.add(RunConfig {
            name: "Run".into(),
            command: "cargo run".into(),
            ..RunConfig::default()
        });
        let mut source = DataSource::new("app");
        source.projects = vec!["/work/a".into()];
        let scan = Scan {
            technologies: vec![socode_core::project_scan::Technology {
                id: "rust".into(),
                name: "Rust".into(),
                icon: "rust".into(),
                suggestions: vec![
                    Suggestion {
                        name: "Run".into(),
                        command: "cargo run".into(),
                        sure: true,
                        ..Suggestion::default()
                    },
                    Suggestion {
                        name: "Tests".into(),
                        command: "cargo test".into(),
                        sure: true,
                        ..Suggestion::default()
                    },
                ],
                ..Default::default()
            }],
            ..Scan::default()
        };
        let setup = Setup::from_scan("/work/a", scan, Some(&runs), &[source.clone()], true);
        assert!(setup.techs[0].actions[0].saved && !setup.techs[0].actions[0].ticked);
        assert!(setup.techs[0].actions[1].ticked);
        assert!(setup.databases[0].saved);
        let mut saved = saved_with(&["/work/a"]);
        saved.sources = vec![source];
        let mut draft = Draft::from_saved(&saved);
        draft.setups.insert("/work/a".into(), setup);
        let changes = changes(&Mode::Again, &saved, &draft);
        assert_eq!(changes.len(), 1);
        assert!(
            matches!(&changes[0], Change::AddAction { config, .. } if config.command == "cargo test" && config.shell)
        );
    }
}
