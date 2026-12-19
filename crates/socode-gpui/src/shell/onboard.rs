//! The shell's side of the onboarding (`crate::onboarding`): opening it on a
//! first launch or from the Onboard commands, drawing it over the whole
//! window, applying its look as it is picked, and applying what Done lists.
use super::*;
use crate::onboarding::{Appearance, Change, Event, Mode, OnboardingView, Saved, Setting};
use socode_core::code::run::{GroupMember, ProjectRuns, RunGroup};
use socode_core::db::source::{DataSource, DataSourceStore};
use std::collections::BTreeMap;

pub(super) struct OnboardingOpen {
    pub(super) view: Entity<OnboardingView>,
    _events: Subscription,
}

impl Shell {
    /// What the onboarding starts from: what is saved now.
    fn onboarding_saved(&self) -> Saved {
        Saved {
            prefs: self.workspace.preferences.clone(),
            projects: (self.workspace.projects.iter())
                .filter(|p| !self.workspace.is_chats(p))
                .cloned()
                .collect(),
            runs: self.workspace.project_runs.clone().into_iter().collect(),
            sources: DataSourceStore::new(&self.database_dir).load(),
            browser: (self.workspace.mode_bar.shown).contains(&crate::modes::AppMode::Browser),
        }
    }

    #[cfg(test)]
    pub(crate) fn onboarding_view(&self) -> Option<Entity<OnboardingView>> {
        self.onboarding.as_ref().map(|open| open.view.clone())
    }

    /// Opens the onboarding over the window. A re-run starts from what is
    /// saved now; `Mode::Project` shows that project's setup alone.
    pub(crate) fn open_onboarding(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.onboarding.is_some() {
            return;
        }
        self.settings = None;
        self.settings_events = None;
        self.settings_overlay_watch = None;
        self.close_menu(cx);
        self.close_preview(cx);
        let saved = self.onboarding_saved();
        // Folders the app has known: archived projects, then the folders of
        // its sessions.
        let mut recent: Vec<String> = self.workspace.archived_projects.clone();
        for summary in self.session_summaries.values() {
            if !recent.contains(&summary.cwd)
                && !self.workspace.projects.contains(&summary.cwd)
                && !self.workspace.is_chats(&summary.cwd)
                && crate::chats::installed(cx).as_deref() != Some(summary.cwd.as_str())
            {
                recent.push(summary.cwd.clone());
            }
        }
        recent.truncate(24);
        let data_dir = locked(&self.store)
            .ok()
            .and_then(|store| store.data_dir().map(std::path::Path::to_path_buf));
        let home = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_default();
        let setting = Setting {
            mode,
            saved,
            data_dir,
            home,
            recent,
            discover: !cfg!(test),
        };
        let view = cx.new(|cx| OnboardingView::new(setting, cx));
        let events = cx.subscribe(&view, |this, _, event: &Event, cx| match event {
            Event::Look(look) => this.apply_look(look, cx),
            Event::SignIn(kind) => this.onboarding_sign_in(*kind, cx),
            Event::Finish(changes) => {
                let changes = changes.clone();
                cx.spawn(async move |this, cx| {
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.finish_onboarding(changes, window, cx)
                    });
                })
                .detach();
            }
            Event::Discard(look) => {
                this.apply_look(look, cx);
                this.close_onboarding(cx);
            }
        });
        self.onboarding = Some(OnboardingOpen {
            view,
            _events: events,
        });
        self.invalidate_chrome(cx);
        cx.notify();
    }

    fn close_onboarding(&mut self, cx: &mut Context<Self>) {
        self.onboarding = None;
        self.invalidate_chrome(cx);
        self.update_chat_visibility(cx);
        cx.notify();
    }

    /// The look the onboarding picked, on the whole app at once.
    fn apply_look(&mut self, look: &Appearance, cx: &mut Context<Self>) {
        let mut prefs = self.workspace.preferences.clone();
        look.apply(&mut prefs);
        if prefs == self.workspace.preferences {
            return;
        }
        self.workspace.preferences = prefs;
        self.apply_preferences(cx);
        self.invalidate_chrome(cx);
        cx.refresh_windows();
        cx.notify();
    }

    /// An agent's own sign-in, as Settings → Providers starts it.
    fn onboarding_sign_in(&mut self, kind: socode_core::provider::Kind, cx: &mut Context<Self>) {
        let action = socode_core::accounts::AuthAction::SignIn;
        if socode_core::accounts::login_arguments(kind, action).is_none() {
            return;
        }
        if let Some(center) = crate::accounts::get(cx) {
            center.update(cx, |center, cx| {
                center.begin_auth(kind, socode_core::accounts::DEFAULT, action, None, cx)
            });
        }
    }

    /// The onboarding over the whole window, below a strip the window drags
    /// by; `None` while it is closed.
    /// The onboarding as a modal over the app: a scrim, and the card
    /// centred on the window. A press on the scrim does nothing; the flow
    /// closes through Done (or Discard on a re-run).
    pub(super) fn onboarding_modal(&self, window: &Window) -> Option<AnyElement> {
        let open = self.onboarding.as_ref()?;
        Some(
            crate::modal::window_overlay(
                window,
                crate::modal::overlay("onboarding", open.view.clone(), |_, _| {}),
            )
            .into_any_element(),
        )
    }

    /// Applies what Done listed, and nothing else. A first launch then shows
    /// the chosen projects open in the sidebar, the first one selected with
    /// its files on the right.
    fn finish_onboarding(
        &mut self,
        changes: Vec<Change>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.onboarding.take() else {
            return;
        };
        let first = *open.view.read(cx).mode() == Mode::First;
        let mut added: Vec<String> = Vec::new();
        let mut runs: BTreeMap<String, ProjectRuns> = BTreeMap::new();
        let mut groups: Vec<(String, socode_core::project_scan::SuggestedGroup)> = Vec::new();
        let mut sources: Option<Vec<DataSource>> = None;
        let mut monday = false;
        let mut import = None;
        let mut prefs = self.workspace.preferences.clone();
        for change in changes {
            match change {
                Change::AddProject(path) => {
                    self.workspace.add_project(&path);
                    added.push(path);
                }
                Change::RemoveProject(path) => self.archive_project(&path, window, cx),
                Change::AddAction { project, config } => {
                    let saved = self.workspace.project_runs.get(&project).cloned();
                    runs.entry(project)
                        .or_insert_with(|| saved.unwrap_or_default())
                        .add(*config);
                }
                Change::AddGroup { project, group } => groups.push((project, group)),
                Change::AddDatabase {
                    source, password, ..
                } => {
                    let list = sources
                        .get_or_insert_with(|| DataSourceStore::new(&self.database_dir).load());
                    if let Some(password) = password.filter(|p| !p.is_empty())
                        && let Err(error) =
                            socode_core::db::source::save_password(&source.id, &password)
                    {
                        self.error = Some(format!("A password was not saved: {error}"));
                    }
                    socode_core::db_bridge::forget_source(&source.id);
                    match list.iter_mut().find(|s| s.id == source.id) {
                        Some(known) => *known = *source,
                        None => list.push(*source),
                    }
                }
                // The look was applied as it was picked.
                Change::Mode(_) | Change::Theme { .. } | Change::Scale(_) | Change::Photo(_) => {}
                Change::DefaultAgent(agent) => prefs.default_provider = Some(agent),
                Change::Place { app, to } => prefs.set_sidebar_place(&app, to),
                Change::Browser(on) => {
                    let shown = &mut self.workspace.mode_bar.shown;
                    let browser = crate::modes::AppMode::Browser;
                    shown.retain(|mode| *mode != browser);
                    if on {
                        let at = shown.len().min(1);
                        shown.insert(at, browser);
                    }
                    self.workspace.normalize_modes();
                }
                Change::Notifications(on) => prefs.notifications = on,
                Change::IdleAgents(agents) => prefs.idle_agents = agents,
                Change::IdleTimeout(minutes) => prefs.idle_agent_minutes = minutes,
                Change::ConnectMonday => monday = true,
                Change::ImportBrowser(pick) => import = Some(pick),
            }
        }
        // Groups name their members by the actions' names, new or saved.
        for (project, suggested) in groups {
            let saved = self.workspace.project_runs.get(&project).cloned();
            let project_runs = runs
                .entry(project)
                .or_insert_with(|| saved.unwrap_or_default());
            let mut group = RunGroup::named(&suggested.name);
            for name in &suggested.members {
                if let Some(config) = (project_runs.configs.iter()).find(|c| c.label() == *name) {
                    group.members.push(GroupMember {
                        config: config.id.clone(),
                        label: config.label(),
                        wait: config.ready,
                        ..GroupMember::default()
                    });
                }
            }
            project_runs.add_group(group);
        }
        for (project, project_runs) in runs {
            self.save_project_runs(&project, project_runs, cx);
        }
        if let Some(list) = sources {
            if let Err(error) = DataSourceStore::new(&self.database_dir).save(&list) {
                self.error = Some(format!("Data sources were not saved: {error}"));
            }
            if let Some(database) = self.database.clone() {
                database.update(cx, |view, cx| view.reload_sources(cx));
            }
        }
        prefs.onboarded = true;
        if prefs != self.workspace.preferences {
            self.workspace.preferences = prefs;
            self.apply_preferences(cx);
        }
        // New projects open in the sidebar, with their New session row.
        for path in &added {
            self.workspace.project_rail_expanded.insert(path.clone());
        }
        if first && let Some(project) = added.first().cloned() {
            self.select_project(project, window, cx);
            self.workspace.right_panel_tab = crate::right_panel::RightTab::Files;
            self.workspace.right_panel_open = true;
            self.sync_right_panel(cx);
            self.ensure_project_session(window, cx);
        }
        if let Some(pick) = import {
            self.import_browser_profile(pick, cx);
        }
        if monday {
            self.open_inbox(window, cx);
            if let Some(inbox) = &self.inbox {
                inbox.update(cx, |inbox, cx| inbox.open_connection("monday".into(), cx));
            }
        }
        self.persist(cx);
        self.invalidate_chrome(cx);
        self.update_chat_visibility(cx);
        self.projects_frame.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// Brings a browser profile's cookies and passwords over, as Settings'
    /// import does, in the background.
    fn import_browser_profile(
        &mut self,
        pick: crate::onboarding::model::BrowserPick,
        cx: &mut Context<Self>,
    ) {
        let importer = crate::browser::import::importer(cx);
        let root = (self.browser_data_dir())
            .map(|dir| dir.join("Browser"))
            .unwrap_or_else(|| std::env::temp_dir().join("socode-browser"));
        let list = cx.background_executor().spawn({
            let importer = importer.clone();
            async move { importer.discover() }
        });
        cx.spawn(async move |this, cx| {
            let profile = list
                .await
                .into_iter()
                .filter(|b| b.browser == pick.browser)
                .flat_map(|b| b.profiles)
                .find(|p| p.folder == pick.folder);
            let Some(profile) = profile else {
                return;
            };
            let request = socode_core::browser::import::ImportRequest {
                profile,
                cookies: true,
                passwords: true,
            };
            let outcome = crate::settings::import_browser_profile(
                importer,
                root,
                crate::browser::Profile::Default,
                request,
                cx,
                |_, _| {},
            )
            .await;
            if let crate::settings::ImportStatus::Failed(error) = outcome {
                let _ = this.update(cx, |this, cx| {
                    this.error = Some(format!("{} was not brought over: {error}", pick.label));
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::super::project_rail::ProjectRailRow;
    use super::*;
    use crate::onboarding::model::Candidate;
    use gpui::{TestAppContext, VisualTestContext, WindowHandle};
    use socode_core::store::Store;

    /// A fresh install: an empty database and the fresh-install state, the
    /// app started in `home`.
    fn fresh(cx: &mut TestAppContext) -> (WindowHandle<Shell>, Database) {
        let store: Database = Arc::new(Mutex::new(
            Store::open(std::path::Path::new(":memory:")).unwrap(),
        ));
        let saved = Workspace::fresh_install_json();
        let shell_store = store.clone();
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|cx| {
                    Shell::new(
                        shell_store,
                        Vec::new(),
                        "/Users/someone".into(),
                        Some(saved),
                        cx,
                    )
                })
            })
            .unwrap()
        });
        cx.refresh().unwrap();
        cx.run_until_parked();
        (window, store)
    }

    fn ticked(path: &str) -> Candidate {
        Candidate {
            path: path.into(),
            name: crate::workspace::project_name(path),
            techs: Vec::new(),
            note: "~/Dev".into(),
            ticked: true,
        }
    }

    fn user_projects(shell: &Shell) -> Vec<String> {
        (shell.workspace.projects.iter())
            .filter(|p| !shell.workspace.is_chats(p))
            .cloned()
            .collect()
    }

    #[gpui::test]
    fn onboard_fresh_install_opens_onboarding_and_lists_no_project(cx: &mut TestAppContext) {
        let (window, store) = fresh(cx);
        window
            .update(cx, |shell, _, cx| {
                let view = shell.onboarding_view().expect("the onboarding is open");
                assert_eq!(*view.read(cx).mode(), Mode::First);
                assert_eq!(view.read(cx).step(), crate::onboarding::Step::Welcome);
                assert!(
                    user_projects(shell).is_empty(),
                    "no folder is listed for the user"
                );
                assert!(shell.order.is_empty() && shell.workspace.active.is_none());
                assert!(!shell.workspace.preferences.onboarded);
            })
            .unwrap();
        // Nothing was created behind it either.
        assert!(locked(&store).unwrap().sessions().unwrap().is_empty());
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        assert!(visual.debug_bounds("onboarding").is_some());
        assert!(visual.debug_bounds("onboard-start").is_some());
    }

    #[gpui::test]
    fn onboard_existing_install_does_not_open_it(cx: &mut TestAppContext) {
        // A workspace saved before the onboarding existed has no `onboarded`.
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, _| {
                assert!(shell.workspace.preferences.onboarded);
                assert!(shell.onboarding.is_none());
                assert_eq!(
                    user_projects(shell),
                    ["/work/another-project", "/work/monocode"]
                );
            })
            .unwrap();
        // Saved with the key off but with projects: still an existing install.
        let mut state = Workspace::default();
        state.preferences.onboarded = false;
        state.add_project("/work/a");
        let saved = serde_json::to_string(&state).unwrap();
        assert!(!crate::onboarding::first_launch_saved(Some(&saved)));
        let restored = Workspace::restore(Some(&saved), &[], "/work/a");
        assert!(!crate::onboarding::first_launch(&restored, &[]));
        assert!(crate::onboarding::first_launch_saved(Some(
            &Workspace::fresh_install_json()
        )));
    }

    #[gpui::test]
    fn onboard_finishing_with_two_projects_lists_exactly_those_open_with_new_session_rows(
        cx: &mut TestAppContext,
    ) {
        let (window, _) = fresh(cx);
        let (a, b) = ("/work/alpha", "/work/beta");
        window
            .update(cx, |shell, _, cx| {
                let view = shell.onboarding_view().unwrap();
                view.update(cx, |view, cx| {
                    view.draft.offer(vec![
                        ticked(a),
                        ticked(b),
                        Candidate {
                            ticked: false,
                            ..ticked("/work/gamma")
                        },
                    ]);
                    view.go(crate::onboarding::Step::Done, cx);
                    view.finish(cx);
                });
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                assert!(shell.onboarding.is_none());
                assert_eq!(user_projects(shell), [a, b]);
                assert!(shell.workspace.preferences.onboarded);
                for project in [a, b] {
                    assert!(shell.project_rail_expanded(project), "{project} is open");
                    let rows = shell.project_rail_tree_children(project, cx);
                    assert!(
                        matches!(rows.as_slice(), [ProjectRailRow::NewSession { project: p, .. }] if p == project),
                        "{project} shows New session"
                    );
                }
                assert_eq!(shell.workspace.project, a);
                assert!(shell.workspace.right_panel_open);
                assert_eq!(
                    shell.workspace.right_panel_tab,
                    crate::right_panel::RightTab::Files
                );
            })
            .unwrap();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        assert!(visual.debug_bounds("onboarding").is_none());
        assert!(visual.debug_bounds("rail-new-session-0").is_some());
        assert!(visual.debug_bounds("rail-new-session-1").is_some());
    }

    /// The parts of the workspace the onboarding could change.
    fn snapshot(shell: &Shell) -> serde_json::Value {
        let w = &shell.workspace;
        serde_json::json!({
            "projects": w.projects,
            "archived": w.archived_projects,
            "project": w.project,
            "preferences": w.preferences,
            "runs": w.project_runs,
            "modes": w.mode_bar,
            "expanded": w.project_rail_expanded,
            "sources": DataSourceStore::new(&shell.database_dir).load(),
        })
    }

    #[gpui::test]
    fn onboard_rerun_with_no_changes_changes_nothing(cx: &mut TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        let mut before = serde_json::Value::Null;
        window
            .update(cx, |shell, _, cx| {
                before = snapshot(shell);
                shell.open_onboarding(Mode::Again, cx);
                let view = shell.onboarding_view().unwrap();
                view.update(cx, |view, cx| {
                    // Walk every step, then Save.
                    for step in crate::onboarding::Step::ALL {
                        view.go(step, cx);
                    }
                    assert!(view.changes().is_empty(), "{:?}", view.changes());
                    view.finish(cx);
                });
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                assert!(shell.onboarding.is_none());
                assert_eq!(snapshot(shell), before);
            })
            .unwrap();
        // Twice in a row: still nothing.
        window
            .update(cx, |shell, _, cx| {
                shell.open_onboarding(Mode::Again, cx);
                let view = shell.onboarding_view().unwrap();
                view.update(cx, |view, cx| view.finish(cx));
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| assert_eq!(snapshot(shell), before))
            .unwrap();
    }

    #[gpui::test]
    fn onboard_rerun_diff_lists_an_added_project(cx: &mut TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                shell.open_onboarding(Mode::Again, cx);
                let view = shell.onboarding_view().unwrap();
                view.update(cx, |view, cx| {
                    view.draft.offer(vec![ticked("/work/third")]);
                    view.go(crate::onboarding::Step::Done, cx);
                    assert_eq!(view.changes(), [Change::AddProject("/work/third".into())]);
                    assert_eq!(
                        view.changes()[0].line().1,
                        "Add project third to the sidebar"
                    );
                });
            })
            .unwrap();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        assert!(visual.debug_bounds("onboard-change-0").is_some());
        assert!(visual.debug_bounds("onboard-change-2").is_none());
        window
            .update(visual, |shell, _, cx| {
                let view = shell.onboarding_view().unwrap();
                view.update(cx, |view, cx| view.finish(cx));
            })
            .unwrap();
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                assert_eq!(
                    user_projects(shell),
                    ["/work/another-project", "/work/monocode", "/work/third"]
                );
                assert!(
                    shell
                        .workspace
                        .project_rail_expanded
                        .contains("/work/third")
                );
                // A re-run does not move the user elsewhere.
                assert_eq!(shell.workspace.project, "/work/monocode");
            })
            .unwrap();
    }

    #[gpui::test]
    fn onboard_discard_puts_the_look_back(cx: &mut TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        let mut theme = String::new();
        let view = window
            .update(cx, |shell, _, cx| {
                theme = shell.workspace.preferences.workspace_theme.clone();
                shell.open_onboarding(Mode::Again, cx);
                shell.onboarding_view().unwrap()
            })
            .unwrap();
        view.update(cx, |view, cx| {
            view.draft.appearance.theme = "moss".into();
            view.draft.appearance.scale = 110;
            view.look_changed(cx);
        });
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                // Applied live.
                assert_eq!(shell.workspace.preferences.workspace_theme, "moss");
                assert_eq!(shell.workspace.preferences.ui_scale, 110);
            })
            .unwrap();
        view.update(cx, |view, cx| view.discard(cx));
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                assert!(shell.onboarding.is_none());
                assert_eq!(shell.workspace.preferences.workspace_theme, theme);
                assert_eq!(shell.workspace.preferences.ui_scale, 100);
            })
            .unwrap();
    }

    #[gpui::test]
    fn onboard_project_setup_saves_ticked_actions_and_their_group(cx: &mut TestAppContext) {
        use socode_core::project_scan::{Scan, SuggestedGroup, Suggestion, Technology};
        let (window, _, _) = super::super::tests::window(cx);
        let project = "/work/monocode";
        let suggestion = |name: &str, command: &str, sure: bool| Suggestion {
            name: name.into(),
            icon: "play".into(),
            command: command.into(),
            folder: "backend".into(),
            sure,
            ready: socode_core::code::run::Wait::Port(8000),
            ..Suggestion::default()
        };
        window
            .update(cx, |shell, _, cx| {
                shell.open_onboarding(Mode::Project(project.into()), cx);
                let view = shell.onboarding_view().unwrap();
                view.update(cx, |view, cx| {
                    view.set_scan(
                        project,
                        Scan {
                            technologies: vec![Technology {
                                id: "django".into(),
                                name: "Django".into(),
                                icon: "django".into(),
                                folder: "backend".into(),
                                suggestions: vec![
                                    suggestion("Backend", "$PYTHON manage.py runserver", true),
                                    suggestion("Migrate", "$PYTHON manage.py migrate", false),
                                ],
                                ..Technology::default()
                            }],
                            groups: vec![SuggestedGroup {
                                name: "Full stack".into(),
                                members: vec!["Backend".into()],
                            }],
                            databases: Vec::new(),
                        },
                        cx,
                    );
                    // A re-run ticks nothing new by itself.
                    assert!(view.changes().is_empty(), "{:?}", view.changes());
                    let setup = view.draft.setups.get_mut(project).unwrap();
                    setup.techs[0].actions[0].ticked = true;
                    setup.groups[0].ticked = true;
                    assert_eq!(view.changes().len(), 2, "{:?}", view.changes());
                    view.finish(cx);
                });
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                let runs = &shell.workspace.project_runs[project];
                assert_eq!(runs.configs.len(), 1);
                let config = &runs.configs[0];
                assert_eq!(config.name, "Backend");
                assert_eq!(config.cwd, "backend");
                assert!(config.shell);
                assert_eq!(config.icon, "play");
                assert_eq!(runs.groups.len(), 1);
                assert_eq!(runs.groups[0].members[0].config, config.id);
                assert_eq!(
                    runs.groups[0].members[0].wait,
                    socode_core::code::run::Wait::Port(8000)
                );
            })
            .unwrap();
    }
}
