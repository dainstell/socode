//! Settings → Integrations: the work trackers and code hosts the Inbox reads.
//! For monday.com also the boards the Inbox follows; and the tracker and
//! board (a Linear team) a project works from (`.socode/integrations.json`,
//! committed so the team shares it).
use crate::{
    input::{self, Input},
    settings::{
        Section, SettingsEvent, SettingsView,
        widgets::{RED, note, primary_button, secondary_button},
    },
    theme::*,
};
use gpui::{AnyElement, Context, Entity, SharedString, Task, div, prelude::*, px, rgb};
use socode_core::{
    inbox::{OptionRow, Status, linear, monday},
    integrations::{
        BoardRoles, BoardSchema, ProjectIntegrations, Provider, Role, StatusKey, TrackerBinding,
        sprint::SprintSource, start::StartPrefs,
    },
};
use std::path::{Path, PathBuf};

/// The status map's selects, one per SOCode status.
const STATUS_SELECTS: [(StatusKey, &str); 4] = [
    (StatusKey::Todo, "monday-map-todo"),
    (StatusKey::InProgress, "monday-map-in-progress"),
    (StatusKey::InReview, "monday-map-in-review"),
    (StatusKey::Done, "monday-map-done"),
];

/// The column roles a binding can override, with their selects. Kept under
/// the `*` key, so every sprint board (copies of one template) shares them.
const ROLE_SELECTS: [(Role, &str); 4] = [
    (Role::Status, "monday-role-status"),
    (Role::People, "monday-role-people"),
    (Role::Points, "monday-role-points"),
    (Role::Priority, "monday-role-priority"),
];

/// The settings field holding the per-user branch prefix.
const BRANCH_PREFIX: &str = "monday-branch-prefix";

/// The sprint source select's value for a binding.
pub(in crate::settings) fn sprint_source_id(source: Option<&SprintSource>) -> &'static str {
    match source {
        // A Linear team's cycles are its only source.
        // A Linear team's cycles and a GitHub project's iterations are
        // their only sources.
        None
        | Some(SprintSource::LinearCycles { .. })
        | Some(SprintSource::GitHubIterations { .. })
        | Some(SprintSource::JiraBoard { .. })
        | Some(SprintSource::WholeBoard { .. }) => "auto",
        Some(SprintSource::DevBoards { .. }) => "dev",
        Some(SprintSource::BoardPerSprint { .. }) => "per-board",
    }
}

/// The source the select's `choice` stands for, keeping what the binding
/// already says about it. A Sprints board's tasks are the bound board's,
/// linked by its sprint column.
pub(in crate::settings) fn sprint_source_for(
    choice: &str,
    draft: &TrackerBinding,
    schema: Option<&BoardSchema>,
) -> Option<SprintSource> {
    let current = draft.sprint_source.clone();
    match choice {
        "dev" => Some(match current {
            Some(source @ SprintSource::DevBoards { .. }) => source,
            _ => SprintSource::DevBoards {
                sprints_board: String::new(),
                tasks_board: draft.board.clone(),
                sprint_column: schema
                    .and_then(|s| draft.roles_for(s).sprint)
                    .unwrap_or_default(),
            },
        }),
        "per-board" => Some(match current {
            Some(source @ SprintSource::BoardPerSprint { .. }) => source,
            _ => SprintSource::BoardPerSprint {
                boards: Vec::new(),
                workspace: None,
                backlog_board: None,
            },
        }),
        _ => None,
    }
}

/// Sets (or, with an empty `column`, clears) the shared override of `role`.
pub(in crate::settings) fn set_role_override(
    draft: &mut TrackerBinding,
    role: Role,
    column: String,
) {
    let roles = draft.roles.entry("*".into()).or_default();
    roles.set(role, (!column.is_empty()).then_some(column));
    if roles.is_empty() {
        draft.roles.remove("*");
    }
}

/// What the page knows about monday.com beyond the Inbox's connection list.
#[derive(Default)]
pub(in crate::settings) struct IntegrationsState {
    /// The sign-in as read here; `None` until read, or without an app database.
    pub(in crate::settings) monday: Option<Status>,
    /// Every board the user can see.
    pub(in crate::settings) boards: Vec<OptionRow>,
    pub(in crate::settings) boards_loading: bool,
    pub(in crate::settings) boards_error: Option<String>,
    /// The tracker `saved` and `draft` are of.
    pub(in crate::settings) provider: Provider,
    /// The Linear teams or GitHub projects, once asked for, and whose.
    pub(in crate::settings) teams: Option<(Provider, Result<Vec<OptionRow>, String>)>,
    pub(in crate::settings) teams_loading: bool,
    /// The project `saved` and `draft` belong to.
    pub(in crate::settings) project: Option<String>,
    pub(in crate::settings) saved: Option<TrackerBinding>,
    pub(in crate::settings) draft: TrackerBinding,
    /// The draft board's columns and labels.
    pub(in crate::settings) schema: Option<BoardSchema>,
    pub(in crate::settings) schema_loading: bool,
    pub(in crate::settings) schema_error: Option<String>,
    /// What Save or Remove last said.
    pub(in crate::settings) notice: Option<Result<String, String>>,
    load: Option<Task<()>>,
    schema_task: Option<Task<()>>,
    teams_task: Option<Task<()>>,
}

/// Who a token signed in as: email, team and site.
fn account_label(status: &Status) -> String {
    let parts = [&status.email, &status.organization, &status.site]
        .into_iter()
        .filter(|part| !part.is_empty())
        .map(String::as_str)
        .collect::<Vec<_>>();
    if parts.is_empty() {
        "Connected".into()
    } else {
        parts.join(" · ")
    }
}

fn board_label(board: &OptionRow) -> SharedString {
    if board.key.is_empty() {
        board.name.clone().into()
    } else {
        format!("{} · {}", board.name, board.key).into()
    }
}

fn error_line(text: String) -> AnyElement {
    div()
        .px_4()
        .pb(px(14.))
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(rgb(RED))
        .child(text)
        .into_any_element()
}

impl SettingsView {
    fn app_data_dir(&self) -> Option<PathBuf> {
        let store = self.ctx.store.clone()?;
        crate::runtime::locked(&store.0)
            .ok()?
            .data_dir()
            .map(Path::to_path_buf)
    }

    pub(in crate::settings) fn monday_connected(&self) -> bool {
        match &self.integrations.monday {
            Some(status) => status.connected,
            None => (self.ctx.inbox_connections.get("monday")).is_some_and(|(on, _)| *on),
        }
    }

    /// Whether `provider` has a token here.
    pub(in crate::settings) fn tracker_connected(&self, provider: Provider) -> bool {
        match provider {
            Provider::Monday => self.monday_connected(),
            Provider::Linear | Provider::GitHub | Provider::Jira => {
                (self.ctx.inbox_connections.get(provider.id())).is_some_and(|(on, _)| *on)
            }
        }
    }

    /// The boards (Linear: teams; GitHub: projects) the project board can
    /// be picked from.
    fn project_boards(&self) -> Vec<OptionRow> {
        let provider = self.integrations.provider;
        match (provider, &self.integrations.teams) {
            (Provider::Monday, _) => self.integrations.boards.clone(),
            (_, Some((whose, Ok(teams)))) if *whose == provider => teams.clone(),
            _ => Vec::new(),
        }
    }

    /// The Linear teams or the GitHub projects (as the project's GitHub
    /// account sees them), once.
    fn load_teams(&mut self, cx: &mut Context<Self>) {
        let state = &self.integrations;
        let provider = state.provider;
        if provider == Provider::Monday
            || state.teams.as_ref().is_some_and(|(p, _)| *p == provider)
            || state.teams_loading
            || !self.tracker_connected(provider)
        {
            return;
        }
        let Some(dir) = self.app_data_dir() else {
            return;
        };
        let project =
            (!self.selected_project.is_empty()).then(|| PathBuf::from(&self.selected_project));
        self.integrations.teams_loading = true;
        let work = cx.background_executor().spawn(async move {
            match provider {
                Provider::Linear => linear::linear_list_teams(dir).map(|teams| {
                    (teams.into_iter())
                        .map(|t| OptionRow {
                            id: t.id,
                            name: t.name,
                            key: t.key,
                        })
                        .collect::<Vec<_>>()
                }),
                _ => socode_core::integrations::connect_sprints_in(provider, project.as_deref())
                    .and_then(|client| client.boards())
                    .map(|boards| {
                        (boards.into_iter())
                            .map(|b| OptionRow {
                                id: b.id,
                                name: b.name,
                                key: b.workspace.unwrap_or_default(),
                            })
                            .collect()
                    })
                    .map_err(|e| e.to_string()),
            }
        });
        self.integrations.teams_task = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.integrations.teams_loading = false;
                this.integrations.teams = Some((provider, result));
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The tracker select moved: that provider's binding, if the project
    /// has one, else a new draft.
    pub(in crate::settings) fn choose_provider(
        &mut self,
        provider: Provider,
        cx: &mut Context<Self>,
    ) {
        if self.integrations.provider == provider {
            return;
        }
        let saved = (!self.selected_project.is_empty())
            .then(|| {
                ProjectIntegrations::load(Path::new(&self.selected_project))
                    .binding_of(provider)
                    .cloned()
            })
            .flatten();
        let state = &mut self.integrations;
        state.provider = provider;
        state.draft = saved.clone().unwrap_or_default();
        state.saved = saved;
        state.schema = None;
        state.schema_loading = false;
        state.schema_error = None;
        state.schema_task = None;
        state.notice = None;
        self.load_teams(cx);
        self.load_monday_schema(cx);
        cx.notify();
    }

    /// The per-user branch prefix field, filled from the saved choices.
    fn branch_prefix_field(&mut self, cx: &mut Context<Self>) -> Entity<Input> {
        if let Some(input) = self.fields.get(BRANCH_PREFIX) {
            return input.clone();
        }
        let saved = self
            .app_data_dir()
            .map(|dir| StartPrefs::load(&dir).name_prefix)
            .unwrap_or_default();
        let input = cx.new(|cx| {
            let mut input = Input::field("Branch prefix", "Team/Feature", content(0.35), cx);
            input.set_font_size(12.);
            input
        });
        input.update(cx, |input, cx| input.set_text(saved, cx));
        self._subscriptions
            .push(cx.subscribe(&input, |this, _, _: &input::Changed, cx| {
                this.save_branch_prefix(cx)
            }));
        self.fields.insert(BRANCH_PREFIX, input.clone());
        input
    }

    /// Keeps the typed prefix as the Start dialog's next suggestion; it is
    /// the user's, so it lives in the data folder, not the project's file.
    pub(in crate::settings) fn save_branch_prefix(&mut self, cx: &mut Context<Self>) {
        let (Some(dir), Some(input)) = (self.app_data_dir(), self.fields.get(BRANCH_PREFIX)) else {
            return;
        };
        let prefix = input.read(cx).content.trim().trim_matches('/').to_owned();
        let mut prefs = StartPrefs::load(&dir);
        if prefs.name_prefix != prefix {
            prefs.name_prefix = prefix;
            if let Err(error) = prefs.save(&dir) {
                self.integrations.notice = Some(Err(error));
            }
        }
        cx.notify();
    }

    /// Entering Integrations reads monday's sign-in and boards once.
    pub(in crate::settings) fn watch_integrations(&mut self, cx: &mut Context<Self>) {
        if self.section == Section::Integrations
            && self.integrations.monday.is_none()
            && !self.integrations.boards_loading
        {
            self.load_monday(false, cx);
        }
    }

    /// The sign-in, then the boards; `refresh` asks monday instead of the cache.
    fn load_monday(&mut self, refresh: bool, cx: &mut Context<Self>) {
        let Some(dir) = self.app_data_dir() else {
            return;
        };
        self.integrations.boards_loading = true;
        self.integrations.boards_error = None;
        let work = cx.background_executor().spawn(async move {
            let status = monday::monday_status(dir.clone())?;
            let boards = status
                .connected
                .then(|| monday::monday_list_boards(dir, refresh));
            Ok::<_, String>((status, boards))
        });
        self.integrations.load = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                let state = &mut this.integrations;
                state.boards_loading = false;
                match result {
                    Ok((status, boards)) => {
                        state.monday = Some(status);
                        match boards {
                            Some(Ok(boards)) => state.boards = boards,
                            Some(Err(error)) => state.boards_error = Some(error),
                            None => state.boards.clear(),
                        }
                    }
                    Err(error) => state.boards_error = Some(error),
                }
                this.load_monday_schema(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The draft board's columns and labels, unless already here.
    fn load_monday_schema(&mut self, cx: &mut Context<Self>) {
        let board = self.integrations.draft.board.clone();
        let provider = self.integrations.provider;
        if board.is_empty()
            || !self.tracker_connected(provider)
            || (self.integrations.schema.as_ref()).is_some_and(|s| s.id == board)
        {
            return;
        }
        let Some(dir) = self.app_data_dir() else {
            return;
        };
        self.integrations.schema_loading = true;
        self.integrations.schema_error = None;
        let project =
            (!self.selected_project.is_empty()).then(|| PathBuf::from(&self.selected_project));
        let id = board.clone();
        let work = cx.background_executor().spawn(async move {
            match provider {
                Provider::Monday => monday::monday_board(dir, &id, false).map(|s| s.schema),
                _ => socode_core::integrations::connect_sprints_in(provider, project.as_deref())
                    .and_then(|client| client.schema(&id))
                    .map_err(|e| e.to_string()),
            }
        });
        self.integrations.schema_task = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                let state = &mut this.integrations;
                if state.draft.board != board {
                    return;
                }
                state.schema_loading = false;
                match result {
                    Ok(schema) => state.schema = Some(schema),
                    Err(error) => state.schema_error = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The project picker moved: show that project's binding.
    pub(in crate::settings) fn sync_monday_project(&mut self, cx: &mut Context<Self>) {
        if self.integrations.project.as_deref() == Some(self.selected_project.as_str()) {
            return;
        }
        self.integrations.project = Some(self.selected_project.clone());
        let config = if self.selected_project.is_empty() {
            ProjectIntegrations::default()
        } else {
            ProjectIntegrations::load(Path::new(&self.selected_project))
        };
        // The project's tracker, else the first one connected.
        let provider = config.provider().unwrap_or_else(|| {
            (Provider::ALL.into_iter())
                .find(|p| self.tracker_connected(*p))
                .unwrap_or(Provider::Monday)
        });
        let saved = config.binding_of(provider).cloned();
        self.integrations.provider = provider;
        let state = &mut self.integrations;
        // GitHub's projects are the project's account's.
        state.teams = None;
        state.draft = saved.clone().unwrap_or_default();
        state.saved = saved;
        state.schema = None;
        state.schema_loading = false;
        state.schema_error = None;
        state.schema_task = None;
        state.notice = None;
        self.load_teams(cx);
        self.load_monday_schema(cx);
    }

    fn toggle_monday_board(&mut self, board: String, cx: &mut Context<Self>) {
        let boards = &mut self.ctx.monday_boards;
        match boards.iter().position(|b| *b == board) {
            Some(ix) => {
                boards.remove(ix);
            }
            None => boards.push(board),
        }
        cx.emit(SettingsEvent::MondayBoards(self.ctx.monday_boards.clone()));
        cx.notify();
    }

    pub(in crate::settings) fn choose_monday_board(
        &mut self,
        board: String,
        cx: &mut Context<Self>,
    ) {
        if self.integrations.draft.board == board {
            return;
        }
        let board_name = (self.project_boards().iter())
            .find(|b| b.id == board)
            .map(|b| b.name.clone())
            .unwrap_or_default();
        let state = &mut self.integrations;
        // Columns and labels belong to the board they came from.
        state.draft = TrackerBinding {
            board,
            board_name,
            write_back: state.draft.write_back,
            ..Default::default()
        };
        state.schema = None;
        state.schema_error = None;
        state.schema_loading = false;
        state.notice = None;
        self.load_monday_schema(cx);
        cx.notify();
    }

    pub(in crate::settings) fn edit_monday_draft(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut TrackerBinding),
    ) {
        change(&mut self.integrations.draft);
        self.integrations.notice = None;
        cx.notify();
    }

    /// Writes the draft (or, with `remove`, no board) to the project's file.
    pub(in crate::settings) fn save_monday_binding(
        &mut self,
        remove: bool,
        cx: &mut Context<Self>,
    ) {
        if self.selected_project.is_empty() {
            return;
        }
        let project = PathBuf::from(&self.selected_project);
        let mut config = ProjectIntegrations::load(&project);
        let binding = (!remove && !self.integrations.draft.board.is_empty())
            .then(|| self.integrations.draft.clone());
        config.set_binding(self.integrations.provider, binding.clone());
        let state = &mut self.integrations;
        match config.save(&project) {
            Ok(()) => {
                if binding.is_none() {
                    state.draft = TrackerBinding::default();
                    state.schema = None;
                }
                state.saved = binding;
                let file = ProjectIntegrations::shown_path(Some(&project));
                state.notice = Some(Ok(if remove {
                    format!("Removed from {file}.")
                } else {
                    format!("Saved to {file}.")
                }));
                cx.emit(SettingsEvent::IntegrationsChanged);
            }
            Err(error) => state.notice = Some(Err(error)),
        }
        cx.notify();
    }

    pub(super) fn integrations_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut page = vec![self.monday_group(cx)];
        if Provider::ALL.iter().any(|p| self.tracker_connected(*p)) {
            self.sync_monday_project(cx);
            // A tracker connected since: its teams and the board's columns.
            self.load_teams(cx);
            self.load_monday_schema(cx);
            page.push(self.monday_project_group(cx));
        }
        for (id, title, description, label, hint) in [
            (
                "jira",
                "Jira",
                "Jira Cloud issues from the projects you pick.",
                "Connection",
                "Connect your Jira Cloud site with your email and an API token.",
            ),
            (
                "linear",
                "Linear",
                "Issues assigned to you, from the teams you pick.",
                "API key",
                "Create a personal API key in Linear → Settings → Security & Access. Disconnect deletes it.",
            ),
            (
                "github",
                "GitHub",
                "Pull requests, reviews, and issues, read through the GitHub CLI.",
                "Connection",
                "Install GitHub CLI from cli.github.com, run gh auth login in a terminal, then check again. To pick a specific account for one project, open GitHub account… from the project menu.",
            ),
            (
                "gitlab",
                "GitLab",
                "Merge requests from GitLab.com or a self-managed instance.",
                "Connection",
                "Connect GitLab.com or a self-managed GitLab instance. Use a personal access token with API access; the token is stored locally and Disconnect deletes it.",
            ),
            (
                "azuredevops",
                "ADO",
                "Pull requests and Boards work items from your ADO organization.",
                "Connection",
                "Connect your ADO organization with a personal access token (Boards + Repos read & write for comments). The token is stored locally and Disconnect deletes it.",
            ),
        ] {
            let (connected, connection_label) = self
                .ctx
                .inbox_connections
                .get(id)
                .cloned()
                .unwrap_or_else(|| (false, "Checking connection…".into()));
            let mut controls = vec![connection_status(connected, connection_label)];
            if id == "github" {
                controls.push(
                    secondary_button(
                        "github-installation-guide",
                        "Installation guide",
                        false,
                        false,
                    )
                    .child("Installation guide")
                    .on_click(|_, _, cx| cx.open_url("https://cli.github.com/"))
                    .into_any_element(),
                );
                controls.push(
                    secondary_button("github-check-again", "Check again", false, false)
                        .child("Check again")
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(SettingsEvent::ManageInboxProvider("github".into()))
                        }))
                        .into_any_element(),
                );
            } else {
                controls.push(manage_button(id, connected, cx));
            }
            let row = self.row(None, true, label, Some(hint.into()), controls);
            page.push(
                self.group(
                    Some(id),
                    false,
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon(
                            match id {
                                "linear" => "inbox-linear",
                                "jira" => "inbox-jira",
                                "gitlab" => "inbox-gitlab",
                                "azuredevops" => "inbox-azuredevops",
                                _ => "inbox-github",
                            },
                            16.,
                        ))
                        .child(title),
                    Some(description.into()),
                    None,
                    vec![row],
                ),
            );
        }
        page
    }

    fn monday_group(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let connected = self.monday_connected();
        let label = match &self.integrations.monday {
            Some(status) if status.connected => account_label(status),
            Some(_) => "Not connected".into(),
            None => (self.ctx.inbox_connections.get("monday"))
                .map(|(_, label)| label.clone())
                .unwrap_or_else(|| "Checking connection…".into()),
        };
        let controls = vec![
            connection_status(connected, label),
            secondary_button("monday-token-guide", "Token guide", false, false)
                .child("Token guide")
                .on_click(|_, _, cx| cx.open_url(Provider::Monday.token_help_url()))
                .into_any_element(),
            manage_button("monday", connected, cx),
        ];
        let mut rows = vec![self.row(
            None,
            true,
            "API token",
            Some(
                "In monday.com, open your avatar → Developers → API token, or Administration → Connections → Personal API token. Disconnect deletes it."
                    .into(),
            ),
            controls,
        )];
        if connected {
            rows.extend(self.monday_boards_rows(cx));
            let input = self.branch_prefix_field(cx);
            rows.push(self.row(
                Some("monday-branch-prefix"),
                false,
                "Branch prefix",
                Some(
                    "Leading segments of the branch a card starts on, as in Team/Feature/CardTitle/#id. Yours alone; the Start dialog remembers the last one."
                        .into(),
                ),
                vec![
                    div()
                        .debug_selector(|| "settings-monday-branch-prefix".into())
                        .w(px(180.))
                        .h(px(28.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded_md()
                        .border_1()
                        .border_color(content(0.1))
                        .bg(content(0.04))
                        .child(input)
                        .into_any_element(),
                ],
            ));
        }
        self.group(
            Some("monday"),
            true,
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    gpui::img("inbox-monday-color.svg")
                        .size(px(16.))
                        .flex_shrink_0(),
                )
                .child("monday.com"),
            Some(
                "Boards and items from monday.com; each teammate connects with their own personal API token."
                    .into(),
            ),
            None,
            rows,
        )
    }

    fn monday_boards_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let followed = self.ctx.monday_boards.clone();
        let boards = &self.integrations.boards;
        let mut options: Vec<(String, SharedString, bool)> = boards
            .iter()
            .map(|b| (b.id.clone(), board_label(b), followed.contains(&b.id)))
            .collect();
        // A followed board the list lacks (deleted, or out of reach) can still be dropped.
        for id in &followed {
            if !options.iter().any(|(option, _, _)| option == id) {
                options.push((id.clone(), format!("Board {id}").into(), true));
            }
        }
        let summary: SharedString = match followed.as_slice() {
            [] => "None".into(),
            [id] => (boards.iter().find(|b| &b.id == id))
                .map_or_else(|| format!("Board {id}"), |b| b.name.clone())
                .into(),
            many => format!("{} boards", many.len()).into(),
        };
        let loading = self.integrations.boards_loading;
        let picker = self.multi_select(
            "monday-boards",
            "Boards in Inbox",
            summary,
            options,
            None,
            cx,
            |this, id, cx| this.toggle_monday_board(id, cx),
        );
        let refresh = secondary_button("monday-refresh-boards", "Refresh boards", false, loading)
            .child(icon("refresh-cw", 14.))
            .child(if loading {
                "Loading…"
            } else {
                "Refresh boards"
            })
            .when(!loading, |d| {
                d.on_click(cx.listener(|this, _, _, cx| this.load_monday(true, cx)))
            })
            .into_any_element();
        let mut rows = vec![self.row(
            Some("monday-boards"),
            false,
            "Boards in Inbox",
            Some(
                "The boards the Inbox lists, also chosen from its filter menu. A board a project works from is always listed."
                    .into(),
            ),
            vec![picker, refresh],
        )];
        if let Some(error) = self.integrations.boards_error.clone() {
            rows.push(error_line(error));
        }
        rows
    }

    fn monday_project_group(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let picker = (!self.ctx.projects.is_empty()).then(|| self.project_picker(cx));
        let project = (self.ctx.projects.iter())
            .find(|(path, _)| *path == self.selected_project)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| self.ctx.project_label.clone());
        if self.selected_project.is_empty() {
            return self.group(
                Some("monday-project"),
                false,
                "Project board",
                Some("The tracker and board a project works from.".into()),
                picker,
                vec![note("Open a project to choose the board it works from.")],
            );
        }
        let provider = self.integrations.provider;
        let trackers = (Provider::ALL.into_iter())
            .map(|p| {
                let label = if self.tracker_connected(p) {
                    p.label().to_owned()
                } else {
                    format!("{} · not connected", p.label())
                };
                (p.id().to_owned(), SharedString::from(label), None)
            })
            .collect();
        let tracker = self.select(
            "project-tracker",
            "Tracker",
            provider.id(),
            trackers,
            None,
            cx,
            |this, id, cx| {
                if let Some(provider) = Provider::ALL.into_iter().find(|p| p.id() == id) {
                    this.choose_provider(provider, cx);
                }
            },
        );
        let mut rows = vec![self.row(
            Some("project-tracker"),
            true,
            "Tracker",
            Some(
                "Where the project's sprint lives. Each tracker keeps its own board here; the project works from the one chosen."
                    .into(),
            ),
            vec![tracker],
        )];
        if !self.tracker_connected(provider) {
            rows.push(note(match provider {
                Provider::Monday => "Connect monday.com above to choose a board.",
                Provider::Linear => "Connect Linear below to choose a team.",
                Provider::GitHub => "Connect GitHub below (the GitHub CLI) to choose a project.",
                Provider::Jira => "Connect Jira below to choose a board.",
            }));
            rows.push(self.monday_save_row(cx));
            return self.group(
                Some("monday-project"),
                false,
                "Project board",
                Some(format!("The board {project} works from, and what its statuses mean.").into()),
                picker,
                rows,
            );
        }
        let (noun, choose) = match provider {
            Provider::Monday => ("Board", "Choose a board"),
            Provider::Linear => ("Team", "Choose a team"),
            Provider::GitHub => ("Project", "Choose a project"),
            Provider::Jira => ("Board", "Choose a scrum board"),
        };
        let draft = self.integrations.draft.clone();
        let mut board_options = vec![(String::new(), choose.into(), None)];
        board_options
            .extend((self.project_boards().iter()).map(|b| (b.id.clone(), board_label(b), None)));
        if !draft.board.is_empty() && !board_options.iter().any(|(id, _, _)| *id == draft.board) {
            let name = if draft.board_name.is_empty() {
                format!("{noun} {}", draft.board)
            } else {
                draft.board_name.clone()
            };
            board_options.push((draft.board.clone(), name.into(), None));
        }
        let board = self.select(
            "monday-board",
            noun,
            &draft.board,
            board_options,
            None,
            cx,
            |this, board, cx| this.choose_monday_board(board, cx),
        );
        rows.push(self.row(
            None,
            false,
            noun,
            Some(match provider {
                Provider::Monday => "Items, statuses and assignees come from this board.".into(),
                Provider::Linear => {
                    "Issues, workflow states and cycles come from this team.".into()
                }
                Provider::GitHub => {
                    "Items, fields and iterations come from this project. It needs the CLI's project scope: gh auth refresh -s project."
                        .into()
                }
                Provider::Jira => {
                    "Issues, the board's columns and its sprints come from this scrum board.".into()
                }
            }),
            vec![board],
        ));
        if self.integrations.teams_loading {
            rows.push(note("Reading the list…"));
        }
        if let Some((whose, Err(error))) = self.integrations.teams.clone()
            && whose == provider
        {
            rows.push(error_line(error));
        }
        if self.integrations.schema_loading {
            rows.push(note("Reading the board…"));
        }
        if let Some(error) = self.integrations.schema_error.clone() {
            rows.push(error_line(error));
        }
        let schema = (self.integrations.schema.clone()).filter(|s| s.id == draft.board);
        if let Some(schema) = schema {
            rows.extend(self.monday_schema_rows(&schema, &draft, cx));
        }
        rows.push(self.monday_save_row(cx));
        self.group(
            Some("monday-project"),
            false,
            "Project board",
            Some(
                format!(
                    "The {} {project} works from, and what its statuses mean.",
                    match provider {
                        Provider::Monday => "monday.com board",
                        Provider::Linear => "Linear team",
                        Provider::GitHub => "GitHub project",
                        Provider::Jira => "Jira board",
                    }
                )
                .into(),
            ),
            picker,
            rows,
        )
    }

    fn monday_schema_rows(
        &mut self,
        schema: &BoardSchema,
        draft: &TrackerBinding,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        let status_columns = schema
            .columns_of("status")
            .map(|c| (c.id.clone(), SharedString::from(c.title.clone()), None))
            .collect::<Vec<_>>();
        let status_column = (draft.status_column.clone())
            .or_else(|| status_columns.first().map(|(id, _, _)| id.clone()))
            .unwrap_or_default();
        if status_columns.is_empty() {
            rows.push(note(
                "This board has no status column, so SOCode cannot read or move its items' statuses.",
            ));
        } else {
            let select = self.select(
                "monday-status-column",
                "Status column",
                &status_column,
                status_columns,
                None,
                cx,
                |this, column, cx| {
                    if this.integrations.draft.status_column.as_deref() != Some(column.as_str()) {
                        this.edit_monday_draft(cx, |draft| {
                            draft.status_column = Some(column);
                            // Labels belong to the column they came from.
                            draft.status_map.clear();
                        });
                    }
                },
            );
            rows.push(self.row(
                None,
                false,
                "Status column",
                Some("The column SOCode reads and moves.".into()),
                vec![select],
            ));
        }
        let mut people = vec![(String::new(), SharedString::from("Any people column"), None)];
        people.extend(
            schema
                .columns_of("people")
                .map(|c| (c.id.clone(), SharedString::from(c.title.clone()), None)),
        );
        let people_column = draft.people_column.clone().unwrap_or_default();
        let select = self.select(
            "monday-people-column",
            "People column",
            &people_column,
            people,
            None,
            cx,
            |this, column, cx| {
                this.edit_monday_draft(cx, |draft| {
                    draft.people_column = (!column.is_empty()).then_some(column)
                })
            },
        );
        rows.push(self.row(
            None,
            false,
            "People column",
            Some("Where \"Assigned to me\" looks for you.".into()),
            vec![select],
        ));
        let labels = schema.status_options(&status_column).to_vec();
        if !labels.is_empty() {
            for (ix, (key, id)) in STATUS_SELECTS.into_iter().enumerate() {
                let mut options = vec![(String::new(), SharedString::from("Not mapped"), None)];
                options.extend(labels.iter().map(|option| {
                    (
                        option.label.clone(),
                        SharedString::from(option.label.clone()),
                        None,
                    )
                }));
                let value = draft.status_map.get(&key).cloned().unwrap_or_default();
                let select = self.select(
                    id,
                    key.label(),
                    &value,
                    options,
                    None,
                    cx,
                    move |this, label, cx| {
                        this.edit_monday_draft(cx, |draft| {
                            if label.is_empty() {
                                draft.status_map.remove(&key);
                            } else {
                                draft.status_map.insert(key, label);
                            }
                        })
                    },
                );
                rows.push(self.row(
                    None,
                    false,
                    key.label(),
                    (ix == 0).then(|| {
                        "The board label each SOCode status stands for. Unmapped statuses are never written."
                            .into()
                    }),
                    vec![select],
                ));
            }
        }
        let write_back = match draft.write_back {
            None => "ask",
            Some(true) => "on",
            Some(false) => "off",
        };
        let segmented = self.segmented(
            "monday-write-back",
            "Update items on PR",
            write_back,
            &[("ask", "Ask on first PR"), ("on", "On"), ("off", "Off")],
            cx,
            |this, choice, cx| {
                this.edit_monday_draft(cx, |draft| {
                    draft.write_back = match choice {
                        "on" => Some(true),
                        "off" => Some(false),
                        _ => None,
                    }
                })
            },
        );
        rows.push(self.row(
            None,
            false,
            "Update items on PR",
            Some("Move an item to In review when its pull request opens, and to Done when it merges.".into()),
            vec![segmented],
        ));
        match self.integrations.provider {
            Provider::Monday => rows.extend(self.monday_sprint_rows(schema, draft, cx)),
            Provider::Linear => rows.push(note(
                "Sprints are the team's cycles; issues in no cycle are the backlog.",
            )),
            Provider::GitHub => rows.push(note(
                "Sprints are the project's iteration field; items in no iteration are the backlog. Without one, the whole project is one board.",
            )),
            Provider::Jira => rows.push(note(
                "Sprints are the board's sprints; issues in no open sprint are the backlog.",
            )),
        }
        rows
    }

    /// Where the Sprint board finds sprints, and the column roles shared by
    /// the sprint boards.
    fn monday_sprint_rows(
        &mut self,
        schema: &BoardSchema,
        draft: &TrackerBinding,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        let source = sprint_source_id(draft.sprint_source.as_ref());
        let options = [
            ("auto", "Auto"),
            ("dev", "monday dev Sprints board"),
            ("per-board", "One board per sprint"),
        ]
        .into_iter()
        .map(|(id, label)| (id.to_owned(), SharedString::from(label), None))
        .collect();
        let schema_for_source = schema.clone();
        let select = self.select(
            "monday-sprint-source",
            "Sprint source",
            source,
            options,
            None,
            cx,
            move |this, choice, cx| {
                let next =
                    sprint_source_for(&choice, &this.integrations.draft, Some(&schema_for_source));
                this.edit_monday_draft(cx, |draft| draft.sprint_source = next);
            },
        );
        rows.push(self.row(
            Some("monday-sprint-source"),
            false,
            "Sprint source",
            Some("Where the Sprint board finds sprints. Auto detects a Sprints board or boards named like \"Sprint 14 (16/11 - 30/11)\".".into()),
            vec![select],
        ));
        let boards = |none: &str| {
            let mut options = vec![(String::new(), SharedString::from(none.to_owned()), None)];
            options.extend(
                (self.integrations.boards.iter()).map(|b| (b.id.clone(), board_label(b), None)),
            );
            options
        };
        match &draft.sprint_source {
            Some(SprintSource::DevBoards { sprints_board, .. }) => {
                let options = boards("Choose a board");
                let select = self.select(
                    "monday-sprints-board",
                    "Sprints board",
                    sprints_board,
                    options,
                    None,
                    cx,
                    |this, board, cx| {
                        this.edit_monday_draft(cx, |draft| {
                            if let Some(SprintSource::DevBoards { sprints_board, .. }) =
                                &mut draft.sprint_source
                            {
                                *sprints_board = board;
                            }
                        })
                    },
                );
                rows.push(self.row(
                    None,
                    false,
                    "Sprints board",
                    Some("The board whose items are the sprints; this board's tasks link to them.".into()),
                    vec![select],
                ));
            }
            Some(SprintSource::BoardPerSprint { backlog_board, .. }) => {
                let options = boards("No backlog board");
                let value = backlog_board.clone().unwrap_or_default();
                let select = self.select(
                    "monday-backlog-board",
                    "Backlog board",
                    &value,
                    options,
                    None,
                    cx,
                    |this, board, cx| {
                        this.edit_monday_draft(cx, |draft| {
                            if let Some(SprintSource::BoardPerSprint { backlog_board, .. }) =
                                &mut draft.sprint_source
                            {
                                *backlog_board = (!board.is_empty()).then_some(board);
                            }
                        })
                    },
                );
                rows.push(self.row(
                    None,
                    false,
                    "Backlog board",
                    Some("Where cards wait for a sprint.".into()),
                    vec![select],
                ));
            }
            Some(SprintSource::LinearCycles { .. })
            | Some(SprintSource::GitHubIterations { .. })
            | Some(SprintSource::JiraBoard { .. })
            | Some(SprintSource::WholeBoard { .. })
            | None => {}
        }
        let detected = BoardRoles::detect(schema);
        let shared = draft.roles.get("*").cloned().unwrap_or_default();
        for (ix, (role, id)) in ROLE_SELECTS.into_iter().enumerate() {
            let found = detected
                .get(role)
                .and_then(|c| schema.column(c))
                .map(|c| format!("Detected · {}", c.title))
                .unwrap_or_else(|| "Detected · none".into());
            let mut options = vec![(String::new(), SharedString::from(found), None)];
            options.extend(
                schema
                    .columns
                    .iter()
                    .filter(|c| role.kinds().contains(&c.kind.as_str()))
                    .map(|c| (c.id.clone(), SharedString::from(c.title.clone()), None)),
            );
            let value = shared.get(role).unwrap_or_default().to_owned();
            let select = self.select(
                id,
                role.label(),
                &value,
                options,
                None,
                cx,
                move |this, column, cx| {
                    this.edit_monday_draft(cx, |draft| set_role_override(draft, role, column))
                },
            );
            rows.push(self.row(
                None,
                false,
                role.label(),
                (ix == 0).then(|| {
                    "Which column means what on the sprint boards, when the titles do not say it in English."
                        .into()
                }),
                vec![select],
            ));
        }
        rows
    }

    fn monday_save_row(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let state = &self.integrations;
        let unchanged = state.saved.as_ref() == Some(&state.draft)
            || (state.saved.is_none() && state.draft.board.is_empty());
        let can_save = !unchanged && !state.draft.board.is_empty();
        let mut controls = Vec::new();
        if let Some(notice) = state.notice.clone() {
            let (text, color) = match notice {
                Ok(text) => (text, content(0.6)),
                Err(error) => (error, rgb(RED).into()),
            };
            controls.push(
                div()
                    .text_size(px(12.))
                    .text_color(color)
                    .child(text)
                    .into_any_element(),
            );
        }
        if state.saved.is_some() {
            controls.push(
                secondary_button("monday-binding-remove", "Remove", true, false)
                    .child("Remove")
                    .on_click(cx.listener(|this, _, _, cx| this.save_monday_binding(true, cx)))
                    .into_any_element(),
            );
        }
        controls.push(
            primary_button("monday-binding-save", "Save", !can_save)
                .debug_selector(|| "settings-monday-binding-save".into())
                .child("Save")
                .when(can_save, |d| {
                    d.on_click(cx.listener(|this, _, _, cx| this.save_monday_binding(false, cx)))
                })
                .into_any_element(),
        );
        self.row(
            None,
            false,
            "Shared with your team",
            Some(
                format!(
                    "Saved in the project as {}. Commit it so everyone works from the same board and statuses; tokens never go there.",
                    ProjectIntegrations::shown_path(Some(Path::new(&self.selected_project)))
                )
                .into(),
            ),
            controls,
        )
    }
}

fn connection_status(connected: bool, label: String) -> AnyElement {
    div()
        .text_size(px(12.))
        .text_color(content(if connected { 0.7 } else { 0.5 }))
        .child(label)
        .into_any_element()
}

fn manage_button(id: &'static str, connected: bool, cx: &mut Context<SettingsView>) -> AnyElement {
    secondary_button(
        SharedString::from(format!("connect-{id}")),
        if connected { "Manage" } else { "Connect" },
        false,
        false,
    )
    .debug_selector(move || format!("settings-connect-{id}"))
    .child(if connected { "Manage" } else { "Connect" })
    .on_click(
        cx.listener(move |_, _, _, cx| cx.emit(SettingsEvent::ManageInboxProvider(id.into()))),
    )
    .into_any_element()
}
