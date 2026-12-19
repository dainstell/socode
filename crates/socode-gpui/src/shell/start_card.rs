//! Starting work on a monday.com card (docs/native/sprint-board.md, "Start
//! a card"): the Start dialog, opened from the Sprint board and the Inbox,
//! and what Start does. The branch or worktree comes first, on the
//! background executor; a Git error goes back into the dialog, which stays
//! open. Then the chat (new, or an open one) gets the card as its message,
//! Dev mode shows it, and the monday.com writes, the card link and the
//! remembered choices follow in the background. A failed monday.com write
//! is a notice, never a reason to undo the start.
use super::*;
use crate::modes::AppMode;
use crate::sprint_board::start_dialog::{
    DialogEvent, GitStep, Launch, OpenChat, Seed, Setup, StartDialog, git_step,
};
use crate::worktree_switcher::WorktreeFocus;
use socode_core::integrations::start::CardLinks;
use socode_core::worktree;
use std::path::{Path, PathBuf};

/// Chats the dialog lists for "Add to open chat".
const OPEN_CHATS: usize = 15;

/// The open Start dialog.
pub(super) struct OpenStart {
    pub view: Entity<StartDialog>,
    _events: Subscription,
}

impl Shell {
    /// The data folder monday.com's cache and the card links live in.
    fn monday_data_dir(&self, cx: &App) -> Option<PathBuf> {
        crate::runtime::locked(&self.store)
            .ok()
            .and_then(|store| store.data_dir().map(Path::to_path_buf))
            .or_else(|| (self.sprint_board.as_ref()).and_then(|mode| mode.view.read(cx).data_dir()))
    }

    /// The newest chat still here that works on `item`, and its branch.
    fn linked_session(&self, item: &str, cx: &App) -> Option<(i64, Option<String>)> {
        let dir = self.monday_data_dir(cx)?;
        CardLinks::load(&dir)
            .links(item)
            .iter()
            .rev()
            .find(|link| {
                self.session_summaries.contains_key(&link.session_id)
                    && !self.deleting.contains(&link.session_id)
            })
            .map(|link| (link.session_id, link.branch.clone()))
    }

    /// Each open project's chats, newest first.
    fn open_chats(&self) -> HashMap<String, Vec<OpenChat>> {
        let mut chats: HashMap<String, Vec<OpenChat>> = HashMap::new();
        for project in &self.workspace.projects {
            let mut sessions: Vec<&Session> = self
                .project_sessions(project)
                .iter()
                .filter_map(|id| self.session_summaries.get(id))
                .filter(|s| !s.archived && !self.deleting.contains(&s.id))
                .collect();
            sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
            chats.insert(
                project.clone(),
                sessions
                    .into_iter()
                    .take(OPEN_CHATS)
                    .map(|s| OpenChat {
                        id: s.id,
                        title: if s.title.trim().is_empty() {
                            "Untitled chat".into()
                        } else {
                            s.title.clone()
                        },
                    })
                    .collect(),
            );
        }
        chats
    }

    /// "Start" on a Sprint board card: its chat when one still works on
    /// it ("Continue"), else the Start dialog.
    pub(super) fn start_card_from_board(
        &mut self,
        item_id: String,
        board_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((session, _)) = self.linked_session(&item_id, cx) {
            self.open(session, window, cx);
            return;
        }
        let seeded = (self.sprint_board.as_ref())
            .and_then(|mode| mode.view.read(cx).start_seed(&item_id))
            .or_else(|| {
                (self.my_sprint.as_ref()).and_then(|open| open.view.read(cx).start_seed(&item_id))
            });
        let (card, sprint) = match seeded {
            Some((card, sprint)) => (Some(card), sprint),
            None => (None, None),
        };
        let provider =
            (card.as_ref()).map_or(crate::sprint_board::FALLBACK_PROVIDER, |c| c.provider);
        let seed = Seed {
            provider,
            title: card.as_ref().map(|c| c.title.clone()).unwrap_or_default(),
            item_id,
            board_id,
            card,
            sprint,
            project: None,
        };
        self.open_start_dialog(seed, window, cx);
    }

    /// "Start" on a monday item in the Inbox.
    pub(super) fn start_card_from_inbox(
        &mut self,
        item: &socode_core::inbox::Item,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let seed = Seed {
            // The Inbox's cards are monday.com items.
            provider: socode_core::integrations::Provider::Monday,
            item_id: if item.number > 0 {
                item.number.to_string()
            } else {
                item.id.clone()
            },
            board_id: item.project_id.clone(),
            title: item.title.clone(),
            card: None,
            sprint: None,
            project: (!item.project_path.is_empty()).then(|| item.project_path.clone()),
        };
        self.open_start_dialog(seed, window, cx);
    }

    pub(super) fn open_start_dialog(
        &mut self,
        seed: Seed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menu(cx);
        let setup = Setup {
            existing: self.linked_session(&seed.item_id, cx),
            data_dir: self.monday_data_dir(cx),
            projects: self.workspace.projects.clone(),
            active: self.workspace.project.clone(),
            chats: self.open_chats(),
            seed,
        };
        let view = cx.new(|cx| StartDialog::new(setup, cx));
        let events = cx.subscribe_in(&view, window, |this, _, event: &DialogEvent, window, cx| {
            this.answer_start_dialog(event, window, cx)
        });
        window.focus(&view.read(cx).initial_focus(cx), cx);
        self.start_card = Some(OpenStart {
            view,
            _events: events,
        });
        cx.notify();
    }

    fn close_start_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_card = None;
        match (&self.sprint_board, self.workspace.mode) {
            (Some(mode), AppMode::Sprint) => {
                let focus = mode.view.focus_handle(cx);
                window.focus(&focus, cx);
            }
            _ => self.focus_workspace(window, cx),
        }
        cx.notify();
    }

    fn answer_start_dialog(
        &mut self,
        event: &DialogEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            DialogEvent::Cancel => self.close_start_dialog(window, cx),
            DialogEvent::Continue(session) => {
                let session = *session;
                self.close_start_dialog(window, cx);
                self.open(session, window, cx);
            }
            DialogEvent::Start(launch) => self.launch_card_start((**launch).clone(), window, cx),
        }
    }

    /// Makes the branch or worktree, then the chat.
    fn launch_card_start(&mut self, launch: Launch, window: &mut Window, cx: &mut Context<Self>) {
        let step = git_step(&launch.plan);
        if step == GitStep::None {
            self.close_start_dialog(window, cx);
            self.start_card_chat(launch, None, window, cx);
            return;
        }
        if let Some(open) = &self.start_card {
            open.view.update(cx, |dialog, cx| dialog.set_busy(true, cx));
        }
        let store = self.store.clone();
        let project = PathBuf::from(&launch.project);
        let plan = launch.plan.clone();
        let work = cx.background_executor().spawn(async move {
            match step {
                GitStep::Worktree { .. } => {
                    let request = plan
                        .worktree_request(&project)
                        .ok_or("A worktree needs a new branch.")?;
                    let created = worktree::create::create(&request, &store, &|_| {})?;
                    Ok::<_, String>(Some(WorktreeFocus {
                        path: created.path.to_string_lossy().into_owned(),
                        branch: Some(created.branch),
                    }))
                }
                GitStep::Branch { name, base } => {
                    socode_core::git::create_branch_from(&project, &name, base.as_deref())?;
                    Ok(None)
                }
                GitStep::None => Ok(None),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(worktree) => {
                    this.sync_git(cx);
                    if worktree.is_some() {
                        this.invalidate_rail_worktrees(cx);
                        this.refresh_settings_worktrees(cx);
                    }
                    if this.start_card.is_some() {
                        this.close_start_dialog(window, cx);
                    }
                    this.start_card_chat(launch, worktree, window, cx);
                }
                Err(error) => match &this.start_card {
                    Some(open) => open.view.update(cx, |dialog, cx| dialog.fail(error, cx)),
                    None => {
                        this.error = Some(error);
                        cx.notify();
                    }
                },
            });
        })
        .detach();
    }

    /// The card's message in a new chat, or in the open chat chosen.
    fn start_card_chat(
        &mut self,
        launch: Launch,
        worktree: Option<WorktreeFocus>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = launch.chat
            && self.session_summaries.contains_key(&id)
        {
            let mut prompt = launch.plan.prompt.clone();
            if let Some(worktree) = &worktree {
                prompt.push_str(&format!(
                    "\nIts worktree is at `{}`; work there.\n",
                    worktree.path
                ));
            }
            self.show_started_chat(id, window, cx);
            if let Some(view) = self.ensure_session(id, cx) {
                view.update(cx, |view, cx| view.deliver_connected_reply(prompt, cx));
            }
            self.finish_card_start(launch, id, worktree, cx);
            return;
        }
        let cwd = launch.project.clone();
        let defaults =
            session_loading::NewSessionDefaults::read(self.new_chat_choice(&cwd), &cwd, cx);
        let store = self.store.clone();
        let title = launch.title.clone();
        let work_item = socode_core::session_groups::WorkItem {
            kind: "issue".into(),
            repo: String::new(),
            number: launch.plan.item_id.parse().unwrap_or(0),
            url: launch.url.clone(),
        };
        let worktree_cwd = worktree.as_ref().map(|w| w.path.clone());
        self.navigation_revision += 1;
        let revision = self.navigation_revision;
        let work = cx.background_executor().spawn(async move {
            if !Path::new(&cwd).is_dir() {
                return Err("Choose a project folder before starting work on this card".into());
            }
            let store = locked(&store)?;
            let (mut summary, settings) = defaults.create(&store, &cwd, worktree_cwd)?;
            if !title.trim().is_empty() {
                summary.title = title;
                store.title(summary.id, &summary.title)?;
            }
            summary.work_item = Some(work_item);
            store.set_work_item(summary.id, summary.work_item.as_ref())?;
            Ok::<_, String>((summary, settings))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok((summary, settings)) => {
                    let id = summary.id;
                    this.add(summary, cx);
                    this.seed_worktree(id, worktree.as_ref(), cx);
                    if let Some(view) = this.sessions.get(&id) {
                        let prompt = launch.plan.prompt.clone();
                        view.update(cx, |view, cx| view.quick_submit(prompt, settings, cx));
                    }
                    if this.navigation_revision == revision {
                        this.show_started_chat(id, window, cx);
                    }
                    this.persist(cx);
                    this.finish_card_start(launch, id, worktree, cx);
                }
                Err(error) => {
                    this.error = Some(error);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Dev mode, on the chat.
    fn show_started_chat(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.mode != AppMode::Dev {
            self.set_mode(AppMode::Dev, window, cx);
        }
        self.activate_session(id, window, cx);
    }

    /// Records the card link and the choices, then makes the monday.com
    /// writes; the Sprint board then shows "Continue".
    fn finish_card_start(
        &mut self,
        launch: Launch,
        session: i64,
        worktree: Option<WorktreeFocus>,
        cx: &mut Context<Self>,
    ) {
        let work = cx.background_executor().spawn(async move {
            let plan = &launch.plan;
            let mut problems = Vec::new();
            if let Some(dir) = &launch.data_dir {
                let link = plan.link(
                    session,
                    Path::new(&launch.project),
                    worktree.as_ref().map(|w| Path::new(&w.path)),
                );
                if let Err(error) = CardLinks::record(dir, &plan.item_id, link) {
                    problems.push(format!("Could not remember the card's chat: {error}"));
                }
                let mut prefs = plan.prefs.clone();
                if prefs.name_prefix.is_empty() && plan.branch.is_none() {
                    prefs.name_prefix = launch.prefix.clone();
                }
                if let Err(error) = prefs.save(dir) {
                    problems.push(format!("Could not remember the start choices: {error}"));
                }
            }
            let writes =
                plan.set_status.is_some() || plan.assign.is_some() || plan.update.is_some();
            if writes {
                match crate::sprint_board::live_client(
                    plan.provider,
                    Some(Path::new(&launch.project)),
                ) {
                    Err(error) => problems.push(format!(
                        "{} was not updated. {error}",
                        plan.provider.label()
                    )),
                    Ok(client) => {
                        if let Some(status) = &plan.set_status
                            && let Err(error) = client.set_status(
                                &plan.board_id,
                                &plan.item_id,
                                &status.column,
                                &status.label,
                            )
                        {
                            problems.push(format!(
                                "Could not move the card to {}. {error}",
                                status.label
                            ));
                        }
                        if let Some(assign) = &plan.assign
                            && let Err(error) = client.set_people(
                                &plan.board_id,
                                &plan.item_id,
                                &assign.column,
                                &assign.people,
                            )
                        {
                            problems.push(format!("Could not assign you. {error}"));
                        }
                        if let Some(update) = &plan.update
                            && let Err(error) = client.post_update(&plan.item_id, update, None)
                        {
                            problems.push(format!("Could not post the update. {error}"));
                        }
                    }
                }
            }
            problems
        });
        cx.spawn(async move |this, cx| {
            let problems = work.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(mode) = &this.sprint_board {
                    mode.view.update(cx, |board, cx| board.refresh_links(cx));
                }
                if let Some(open) = &this.my_sprint {
                    open.view.update(cx, |view, cx| view.refresh_links(cx));
                }
                if !problems.is_empty() {
                    this.error = Some(format!("The chat started, but: {}", problems.join(" ")));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// "Show on Sprint board" from the Inbox: Sprint mode (or the board's
    /// Dev tab), the card selected when the board shows it.
    pub(super) fn show_card_on_sprint_board(
        &mut self,
        item_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_sprint_board(window, cx);
        if let Some(mode) = &self.sprint_board {
            mode.view
                .update(cx, |board, cx| board.reveal_card(item_id, cx));
        }
    }

    /// An old monday note opens Sprint mode (or the board's Dev tab), as
    /// its board when it has one; "assigned to me" becomes "Only mine".
    pub(super) fn open_monday_note_board(
        &mut self,
        note: &socode_core::monday_note::MondayNote,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_sprint_board(window, cx);
        if let Some(mode) = self.sprint_board.as_ref().filter(|_| note.has_board()) {
            let (id, name, mine) = (note.board.clone(), note.board_name.clone(), note.mine);
            mode.view
                .update(cx, |board, cx| board.show_board(id, name, mine, cx));
        }
    }

    /// The Start dialog over everything but its own popovers.
    pub(super) fn start_card_modal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.start_card.as_ref()?;
        if let Some(focus) = open.view.read(cx).lost_focus(window, cx) {
            window.focus(&focus, cx);
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .child(open.view.clone())
                .into_any_element(),
        )
    }
}

#[cfg(test)]
#[path = "start_card_tests.rs"]
mod tests;
