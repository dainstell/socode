//! The settings surface replaces the rail body and the workspace, preserving
//! open conversations. Its breadcrumb/actions occupy the inset title bar.
use super::*;
use crate::modes::BrowseUserError;
use crate::settings::{BrowserUserAction, Section, SettingsContext, SettingsEvent, SettingsView};
impl Shell {
    /// The scope Settings' "Copy endpoint" hands out: the selected
    /// project, with its focused session, or none outside a project.
    pub(super) fn browser_endpoint_scope(&self) -> Option<socode_core::browser::Scope> {
        if self.workspace.project.is_empty() {
            return None;
        }
        let project = socode_core::files::path_key(&self.workspace.project);
        let session = (self.workspace.active)
            .map(|pane| self.workspace.session_for_pane(pane))
            .filter(|session| {
                (self.session_summaries.get(session))
                    .is_some_and(|s| socode_core::files::path_key(&s.cwd) == project)
            })
            .unwrap_or_default();
        Some(socode_core::browser::Scope {
            session,
            project: self.workspace.project.clone(),
        })
    }

    fn settings_context(&self, cx: &App) -> SettingsContext {
        let mut catalogs = HashMap::new();
        let active = self
            .monos
            .as_ref()
            .filter(|_| self.mono_active(cx))
            .and_then(|m| m.read(cx).chat())
            .or_else(|| {
                self.workspace.active.and_then(|id| {
                    self.sessions
                        .get(&self.workspace.session_for_pane(id))
                        .cloned()
                })
            });
        let mut profiles: HashMap<_, _> = Kind::ALL
            .into_iter()
            .map(|kind| {
                (
                    kind,
                    crate::accounts::get(cx)
                        .map(|center| center.read(cx).selected(kind, &self.workspace.project).id)
                        .unwrap_or_else(|| socode_core::accounts::DEFAULT.into()),
                )
            })
            .collect();
        if let Some(active) = &active {
            let v = active.read(cx);
            profiles.insert(
                Kind::from_id(&v.summary.provider),
                v.settings.account.id.clone(),
            );
        }
        for session in active.iter().chain(self.sessions.values()) {
            let session = session.read(cx);
            if profiles.get(&Kind::from_id(&session.summary.provider))
                != Some(&session.settings.account.id)
            {
                continue;
            }
            if catalogs.contains_key(&session.summary.provider) {
                continue;
            }
            let models = session.settings_models();
            if !models.is_empty() {
                catalogs.insert(session.summary.provider.clone(), models);
            }
        }
        SettingsContext {
            store: Some(crate::settings::SettingsStore(self.store.clone())),
            quick_error: self.quick.error.clone(),
            inbox_connections: self
                .inbox
                .as_ref()
                .map(|inbox| inbox.read(cx).connection_statuses())
                .unwrap_or_default(),
            monday_boards: self.monday_boards(cx),
            sessions: self
                .order
                .iter()
                .map(|&id| {
                    (
                        id,
                        self.session_working_copy(id, cx).to_owned(),
                        self.session_metadata(id, cx).busy,
                    )
                })
                .collect(),
            monos: self
                .monos
                .as_ref()
                .map(|m| {
                    m.read(cx)
                        .roster
                        .monos
                        .iter()
                        .map(|m| crate::settings::MonoSetting {
                            id: m.id.clone(),
                            name: m.label(),
                            mascot: m.mascot.clone(),
                            color: m.color,
                            projects: m.projects.iter().map(|p| self.project_label(p)).collect(),
                            show: m.show_started_sessions_in_sidebar,
                            folders: m.use_sidebar_folders,
                        })
                        .collect()
                })
                .unwrap_or_default(),
            catalogs,
            classic: self.workspace.classic_layout,
            new_layout_boxy: self.workspace.new_layout_boxy,
            browser_scope: self.browser_endpoint_scope(),
            browser_project_isolated: !self.workspace.project.is_empty()
                && (self.workspace.browser_isolated_projects)
                    .contains(&socode_core::files::path_key(&self.workspace.project)),
            browser_users: self.workspace.browse.users(),
            browser_active_user: self.workspace.browse.active_user(),
            cwd: self.workspace.project.clone(),
            project_label: self.project_label(&self.workspace.project),
            projects: self
                .workspace
                .projects
                .iter()
                .map(|path| (path.clone(), self.project_label(path)))
                .collect(),
        }
    }
    /// The boards the Inbox follows: the open view's, else what it saved.
    fn monday_boards(&self, cx: &App) -> Vec<String> {
        match &self.inbox {
            Some(inbox) => inbox.read(cx).monday_boards(),
            None => locked(&self.store)
                .map(|db| socode_core::inbox::ViewState::load(&db).monday_boards)
                .unwrap_or_default(),
        }
    }

    /// Settings chose the boards to follow. An open Inbox takes them into
    /// the state it saves, so its next save cannot put the old ones back.
    fn set_monday_boards(&mut self, boards: Vec<String>, cx: &mut Context<Self>) {
        if let Some(inbox) = self.inbox.clone() {
            inbox.update(cx, |inbox, cx| inbox.set_monday_boards(boards, cx));
        } else if let Err(error) = locked(&self.store).and_then(|db| {
            let mut state = socode_core::inbox::ViewState::load(&db);
            state.monday_boards = boards;
            state.save(&db)
        }) {
            self.error = Some(error);
        }
        self.sync_settings(cx);
    }

    pub(super) fn open_settings(
        &mut self,
        section: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_app_search(cx);
        self.close_preview(cx);
        self.menu = None;
        if self.settings.is_some() {
            self.select_settings(section, cx);
            return;
        }
        self.navigation_revision += 1;
        let context = self.settings_context(cx);
        let prefs = self.workspace.preferences.clone();
        let view = cx.new(|cx| SettingsView::new(section, prefs, context, cx));
        self.settings_events = Some(cx.subscribe_in(
            &view,
            window,
            |this, _, event: &SettingsEvent, window, cx| match event {
                SettingsEvent::Section(section) => this.select_settings(*section, cx),
                SettingsEvent::ManageInboxProvider(provider) => {
                    this.open_inbox(window, cx);
                    if let Some(inbox) = &this.inbox {
                        inbox.update(cx, |inbox, cx| inbox.open_connection(provider.clone(), cx));
                    }
                }
                SettingsEvent::MondayBoards(boards) => this.set_monday_boards(boards.clone(), cx),
                SettingsEvent::IntegrationsChanged => {
                    this.sprint_bindings_changed(cx);
                    if let Some(inbox) = &this.inbox {
                        inbox.update(cx, |inbox, cx| inbox.refresh(cx));
                    }
                }
                SettingsEvent::CheckHarnessUpdates => {
                    let hidden = this.workspace.preferences.hidden_providers.clone();
                    this.notification_state
                        .harness
                        .update(cx, |notice, cx| notice.check_now(hidden, cx));
                }
                SettingsEvent::Changed(prefs) => {
                    #[cfg(target_os = "linux")]
                    if this.workspace.preferences.wayland_window_decorations
                        != prefs.wayland_window_decorations
                        && let Some(decorations) = prefs.wayland_decorations(cx.compositor_name())
                    {
                        window.request_decorations(decorations);
                    }
                    this.workspace.preferences = *prefs.clone();
                    this.apply_preferences(cx);
                    this.sync_chats(window, cx);
                    this.persist(cx);
                    this.invalidate_chrome(cx);
                    cx.notify();
                }
                SettingsEvent::CreateWorktree(project) => this.open_create_worktree_dialog(
                    project.clone(),
                    String::new(),
                    super::worktree_create::WorktreeOrigin::Settings,
                    window,
                    cx,
                ),
                SettingsEvent::WorktreesChanged => this.invalidate_rail_worktrees(cx),
                SettingsEvent::DeleteWorktree { cwd, path } => {
                    this.open_delete_worktree_dialog(cwd.clone(), path.clone(), window, cx)
                }
                SettingsEvent::ChooseBackground => this.choose_chat_background(cx),
                SettingsEvent::ResetMono(id) => {
                    if let Some(m) = this.monos.clone() {
                        let reset = m.update(cx, |m, cx| m.reset_defaults(id, cx));
                        cx.spawn(async move |this, cx| {
                            let result = reset.await;
                            let _ = this.update(cx, |this, cx| {
                                if let Some(settings) = &this.settings {
                                    settings.update(cx, |s, cx| s.management_finished(result, cx));
                                }
                                this.sync_settings(cx);
                            });
                        })
                        .detach();
                    }
                }
                SettingsEvent::Onboard => {
                    this.close_settings(window, cx);
                    this.open_onboarding(crate::onboarding::Mode::Again, cx);
                }
                SettingsEvent::MonoSidebar(id, show, folders) => {
                    if let Some(m) = this.monos.clone() {
                        m.update(cx, |m, cx| m.sidebar_preferences(id, *show, *folders, cx));
                    }
                    this.sync_settings(cx);
                }
                SettingsEvent::ConfigureMono(id) => {
                    this.close_settings(window, cx);
                    if let Some(m) = this.monos.clone() {
                        m.update(cx, |m, cx| m.open_settings(id, window, cx));
                    }
                }
                SettingsEvent::BrowserUser(action) => {
                    this.run_browser_user_action(action.clone(), window, cx)
                }
            },
        ));
        // The search lives in the cached rail, so redraw it as the query moves.
        let mut search_was = view.read(cx).search_state();
        self.settings_overlay_watch = Some(cx.observe(&view, move |this, view, cx| {
            let search = view.read(cx).search_state();
            if search != search_was {
                search_was = search;
                this.invalidate_chrome(cx);
                cx.notify();
            }
        }));
        self.settings = Some(view.clone());
        // Settings has its own complete rail, even when the project rail was hidden.
        self.settings_nav_visible = true;
        self.sidebar_slide = None;
        self.sidebar_fraction = 1.;
        window.focus(&view.focus_handle(cx), cx);
        this_update(self, cx);
    }
    /// Settings → Browser → Users asked for a change to a browser user
    /// (docs/native/browser-dev.md): made through the `browse_*_user`
    /// wrappers, then Settings gets the users back. A removal asks first.
    pub(super) fn run_browser_user_action(
        &mut self,
        action: BrowserUserAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = |this: &Self, profile| {
            (this.workspace.browse.users().into_iter())
                .find(|user| user.profile == profile)
                .map(|user| user.index)
                .ok_or(BrowseUserError::Unknown)
        };
        let done =
            match action {
                // Settings does not open the sign-in: the user is not on screen.
                BrowserUserAction::Add { name, tint, email } => self
                    .browse_add_user(&name, tint, cx)
                    .and_then(|index| match email {
                        Some(email) => self.browse_set_user_email(index, &email, cx),
                        None => Ok(()),
                    }),
                BrowserUserAction::Rename(profile, name) => {
                    index(self, profile).and_then(|index| self.browse_rename_user(index, &name, cx))
                }
                BrowserUserAction::Email(profile, email) => index(self, profile)
                    .and_then(|index| self.browse_set_user_email(index, &email, cx)),
                BrowserUserAction::Tint(profile, tint) => index(self, profile)
                    .and_then(|index| self.browse_set_user_tint(index, tint, cx)),
                BrowserUserAction::Move(profile, to) => {
                    index(self, profile).and_then(|index| self.browse_move_user(index, to, cx))
                }
                BrowserUserAction::Show(profile) => match index(self, profile) {
                    Ok(index) => {
                        self.close_settings(window, cx);
                        self.set_mode(crate::modes::AppMode::Browser, window, cx);
                        self.browse_switch_user(index, window, cx)
                    }
                    Err(error) => Err(error),
                },
                BrowserUserAction::Remove(profile) => {
                    return self.confirm_remove_browser_user(profile, window, cx);
                }
            };
        if let Err(error) = done {
            log::warn!("Settings could not change a browser user: {error:?}");
        }
        self.sync_settings(cx);
    }

    /// Asks before deleting a browser user, saying what goes with it.
    fn confirm_remove_browser_user(
        &mut self,
        profile: socode_browser::profiles::UserProfileId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(user) =
            (self.workspace.browse.users().into_iter()).find(|user| user.profile == profile)
        else {
            return;
        };
        let prompt = window.prompt(
            gpui::PromptLevel::Warning,
            &format!("Remove the browser user “{}”?", user.name),
            Some(
                "Its tabs close, and its sign-ins, passwords, history and extension data are deleted from this Mac the next time SOCode starts. This cannot be undone.",
            ),
            &["Remove", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if prompt.await != Ok(0) {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                // Found again: the order may have changed meanwhile.
                let index = (this.workspace.browse.users().into_iter())
                    .find(|user| user.profile == profile)
                    .map(|user| user.index);
                if let Some(index) = index
                    && let Err(error) = this.browse_remove_user(index, window, cx)
                {
                    log::warn!("Settings could not remove a browser user: {error:?}");
                }
                this.sync_settings(cx);
            });
        })
        .detach();
    }

    pub(super) fn select_settings(&mut self, section: Section, cx: &mut Context<Self>) {
        if let Some(view) = &self.settings {
            view.update(cx, |v, cx| v.select_section(section, cx));
        }
        this_update(self, cx);
    }
    pub(super) fn sync_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self.settings.clone() {
            let context = self.settings_context(cx);
            let prefs = self.workspace.preferences.clone();
            view.update(cx, |v, cx| {
                v.set_context(context, cx);
                v.set_preferences(&prefs, cx);
            });
        }
    }
    pub(super) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = None;
        self.settings_events = None;
        self.settings_overlay_watch = None;
        self.sidebar_slide = None;
        self.sidebar_fraction = if self.workspace.sidebar_visible {
            1.
        } else {
            0.
        };
        self.focus_active(window, cx);
        this_update(self, cx);
    }
    pub(super) fn apply_preferences(&mut self, cx: &mut Context<Self>) {
        self.refresh_notification_permission();
        self.configure_quick_composer(cx);
        // Switching search styles closes an open search of the other style.
        if self
            .app_search
            .as_ref()
            .is_some_and(|s| s.panel != self.workspace.preferences.search_panel)
        {
            self.leave_app_search(cx);
            self.update_chat_visibility(cx);
            self.invalidate_chrome(cx);
        }
        socode_core::cli::initialize(&self.workspace.preferences.binary_paths);
        self.keep_visible_idle_agents(cx);
        socode_core::provider::configure_idle_agents(
            self.workspace.preferences.idle_agents as usize,
        );
        socode_core::provider::configure_idle_timeout(
            self.workspace.preferences.idle_agent_minutes as u64,
        );
        socode_core::accounts::set_claude_entrypoint(self.workspace.preferences.claude_entrypoint);
        self.apply_usage_counts();
        // Turning it off closes the clients' connections: only on a change.
        let external_cdp =
            cfg!(target_os = "macos") && self.workspace.preferences.browser_external_cdp;
        if socode_core::browser::proxy::enabled() != external_cdp {
            socode_core::browser::proxy::set_enabled(external_cdp);
        }
        if let Some(monos) = &self.monos {
            let prefs = self.workspace.preferences.clone();
            monos.update(cx, |m, cx| m.set_preferences(prefs, cx));
        }
        self.apply_keep_awake(cx);
        crate::app_icon::apply(&self.workspace.preferences.app_icon);
        crate::settings::apply_keybindings(&self.workspace.preferences, cx);
        // After the keymap, so the menu shows rebound shortcuts.
        crate::app_menu::install(&self.workspace.preferences, cx);
        cx.set_global(self.workspace.preferences.clone());
        // Terminals read their text size when they paint.
        for terminal in self
            .terminals
            .values()
            .flatten()
            .chain(self.terminal_pane_views.values())
        {
            terminal.update(cx, |_, cx| cx.notify());
        }
        self.sync_right_panel(cx);
        if let Some(center) = crate::accounts::get(cx) {
            center.update(cx, |center, cx| {
                let changed = center.mask_emails != self.workspace.preferences.mask_emails
                    || center.show_remaining != self.workspace.preferences.show_remaining_usage;
                center.mask_emails = self.workspace.preferences.mask_emails;
                center.show_remaining = self.workspace.preferences.show_remaining_usage;
                if changed {
                    cx.notify();
                }
            });
        }
        for session in self.sessions.values() {
            session.read(cx).transcript.clone().update(cx, |view, cx| {
                view.apply_preferences(&self.workspace.preferences, cx)
            });
        }
        self.usage_footer.update(cx, |footer, cx| {
            footer.set_remaining(self.workspace.preferences.show_remaining_usage, cx)
        });
    }
    fn choose_chat_background(&mut self, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = prompt.await
                && let Some(path) = paths.first()
            {
                let source = path.clone();
                let directory = crate::data_dir().join("backgrounds");
                let work = cx.background_executor().spawn(async move {
                    socode_core::project_appearance::import_image(
                        &source, &directory, "global", false,
                    )
                });
                let result = work.await;
                let _ = this.update_in(cx, |this, window, cx| match result {
                    Ok(path) => {
                        this.workspace.preferences.chat_background = Some(path);
                        this.persist(cx);
                        this.sync_settings(cx);
                        cx.notify();
                    }
                    Err(error) => {
                        let prompt = window.prompt(
                            gpui::PromptLevel::Critical,
                            "Cannot use this image",
                            Some(&error),
                            &["OK"],
                            cx,
                        );
                        cx.spawn(async move |_, _| {
                            let _ = prompt.await;
                        })
                        .detach();
                    }
                });
            }
        })
        .detach();
    }
}
fn this_update(this: &mut Shell, cx: &mut Context<Shell>) {
    this.invalidate_chrome(cx);
    this.update_chat_visibility(cx);
    cx.notify();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tests::window;
    use gpui::TestAppContext;

    #[gpui::test]
    fn settings_changes_browser_users_and_asks_before_removing_one(cx: &mut TestAppContext) {
        use crate::modes::{AppMode, BrowseTint};
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = window(cx);
        let users = |cx: &mut TestAppContext| {
            window
                .update(cx, |shell, _, cx| {
                    let settings = shell.settings.as_ref().unwrap().read(cx);
                    assert_eq!(
                        settings.context().browser_users,
                        shell.workspace.browse.users()
                    );
                    shell.workspace.browse.users()
                })
                .unwrap()
        };
        let run = |action: BrowserUserAction, cx: &mut TestAppContext| {
            window
                .update(cx, |shell, w, cx| {
                    shell.run_browser_user_action(action, w, cx)
                })
                .unwrap();
            cx.run_until_parked();
        };
        window
            .update(cx, |shell, w, cx| {
                shell.open_settings(Section::Browser, w, cx)
            })
            .unwrap();
        cx.run_until_parked();
        let add = |name: &str, email: Option<&str>| BrowserUserAction::Add {
            name: name.into(),
            tint: BrowseTint::Blue,
            email: email.map(Into::into),
        };
        run(add("Work", None), cx);
        run(add("Home", Some("me@home.test")), cx);
        let [first, work, home] = users(cx).try_into().unwrap();
        assert_eq!((work.name.as_str(), work.tint), ("Work", BrowseTint::Blue));
        // An email comes with the user, and opens nothing: Settings stays.
        assert_eq!(work.email, None);
        assert_eq!(home.email.as_deref(), Some("me@home.test"));
        window
            .update(cx, |shell, _, _| {
                assert!(shell.settings.is_some());
                assert_eq!(shell.workspace.browse.active_user(), 0);
            })
            .unwrap();
        run(
            BrowserUserAction::Email(work.profile, " me@work.test ".into()),
            cx,
        );
        run(BrowserUserAction::Email(home.profile, String::new()), cx);
        let now = users(cx);
        assert_eq!(now[1].email.as_deref(), Some("me@work.test"));
        assert_eq!(now[2].email, None);
        run(
            BrowserUserAction::Rename(work.profile, "Clients".into()),
            cx,
        );
        run(BrowserUserAction::Tint(work.profile, BrowseTint::Rose), cx);
        run(BrowserUserAction::Move(home.profile, 0), cx);
        let now = users(cx);
        assert_eq!(
            now.iter().map(|u| u.profile).collect::<Vec<_>>(),
            [home.profile, first.profile, work.profile]
        );
        assert_eq!(
            (now[2].name.as_str(), now[2].tint),
            ("Clients", BrowseTint::Rose)
        );

        // Removing asks; Cancel keeps the user, Remove deletes it.
        run(BrowserUserAction::Remove(home.profile), cx);
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert_eq!(users(cx).len(), 3);
        run(BrowserUserAction::Remove(home.profile), cx);
        cx.simulate_prompt_answer("Remove");
        cx.run_until_parked();
        let now = users(cx);
        assert_eq!(
            now.iter().map(|u| u.profile).collect::<Vec<_>>(),
            [first.profile, work.profile]
        );

        // Show leaves Settings for Browser mode, on the user.
        run(BrowserUserAction::Show(work.profile), cx);
        window
            .update(cx, |shell, _, _| {
                assert!(shell.settings.is_none());
                assert_eq!(shell.workspace.mode, AppMode::Browser);
                assert_eq!(shell.workspace.browse.active_user(), 1);
            })
            .unwrap();
    }

    #[gpui::test]
    fn settings_skill_form_opens_and_cancels_without_leaving_settings(cx: &mut TestAppContext) {
        cx.update(super::super::bind_keys);
        let (window, _, _) = window(cx);
        window
            .update(cx, |shell, w, cx| {
                shell.open_settings(Section::Skills, w, cx)
            })
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        let add = visual.debug_bounds("settings-add-skill").unwrap();
        visual.simulate_click(add.center(), Default::default());
        visual.run_until_parked();
        assert!(visual.debug_bounds("settings-skill-form").is_some());
        assert!(visual.debug_bounds("settings-management-dialog").is_none());
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        assert!(visual.debug_bounds("settings-skill-form").is_none());
        window
            .update(visual, |shell, _, _| assert!(shell.settings.is_some()))
            .unwrap();
    }

    #[gpui::test]
    fn escape_closes_the_inner_settings_dialog_first(cx: &mut TestAppContext) {
        cx.update(super::super::bind_keys);
        let (window, _, _) = window(cx);
        window
            .update(cx, |shell, w, cx| shell.open_settings(Section::Mcp, w, cx))
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        let add = visual.debug_bounds("settings-add-mcp").unwrap();
        visual.simulate_click(add.center(), Default::default());
        visual.run_until_parked();
        assert!(visual.debug_bounds("settings-management-dialog").is_some());
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| assert!(shell.settings.is_some()))
            .unwrap();
        assert!(visual.debug_bounds("settings-management-dialog").is_none());
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| assert!(shell.settings.is_none()))
            .unwrap();
    }
    #[gpui::test]
    fn settings_nav_search_steps_through_results_with_arrows(cx: &mut TestAppContext) {
        cx.update(|cx| {
            super::super::bind_keys(cx);
            crate::input::bind(cx);
            crate::popover::bind(cx);
        });
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = window(cx);
        window
            .update(cx, |shell, w, cx| {
                shell.open_settings(Section::General, w, cx)
            })
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        let back = visual.debug_bounds("settings-nav-back").unwrap();
        let search = visual.debug_bounds("settings-search").unwrap();
        let first = visual.debug_bounds("settings-nav-general").unwrap();
        assert!(search.bottom() < first.top() && first.bottom() < back.top());
        visual.simulate_click(search.center(), Default::default());
        visual.simulate_input("theme");
        visual.run_until_parked();
        assert!(visual.debug_bounds("settings-result-1").is_some());
        visual.simulate_keystrokes("down");
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                assert_eq!(
                    shell.settings.as_ref().unwrap().read(cx).search_state().1,
                    1
                )
            })
            .unwrap();
    }
    #[gpui::test]
    fn settings_replace_native_rail_and_tabs_and_return_to_the_same_session(
        cx: &mut TestAppContext,
    ) {
        cx.update(super::super::bind_keys);
        let (window, _, active) = window(cx);
        window
            .update(cx, |shell, w, cx| shell.focus_active(w, cx))
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.simulate_keystrokes("cmd-,");
        visual.run_until_parked();
        let card = visual.debug_bounds("main-pane-frame").unwrap();
        let header = visual.debug_bounds("settings-header").unwrap();
        let page = visual.debug_bounds("settings-page-header").unwrap();
        assert!(
            header.bottom() <= px(40.),
            "breadcrumb and search live in the title bar"
        );
        // Classic's workspace is boxy: no card inset or border around it.
        assert!(
            (page.left() - card.left() - (card.size.width - px(1024.)).max(px(0.)) / 2. - px(32.))
                .abs()
                < px(1.),
            "React's 32px page padding: page={page:?}, frame={card:?}"
        );
        assert!(visual.debug_bounds("settings-toggle-sounds").is_some());
        assert!(visual.debug_bounds("sidebar-content").is_none());
        for (section, selector) in Section::ALL.into_iter().zip([
            "settings-nav-general",
            "settings-nav-integrations",
            "settings-nav-appearance",
            "settings-nav-terminal",
            "settings-nav-keybindings",
            "settings-nav-browser",
            "settings-nav-chat",
            "settings-nav-providers",
            "settings-nav-performance",
            "settings-nav-mcp",
            "settings-nav-skills",
            "settings-nav-monos",
            "settings-nav-plugins",
            "settings-nav-inbox",
            "settings-nav-worktrees",
        ]) {
            let bounds = visual.debug_bounds(selector).unwrap();
            visual.simulate_click(bounds.center(), Default::default());
            visual.run_until_parked();
            window
                .update(visual, |shell, _, cx| {
                    assert_eq!(shell.settings.as_ref().unwrap().read(cx).section, section)
                })
                .unwrap();
            assert!(
                visual.debug_bounds("settings-page-header").is_some(),
                "page {} renders",
                section.label()
            );
        }
        let back = visual.debug_bounds("settings-nav-back").unwrap();
        visual.simulate_click(back.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                assert!(shell.settings.is_none());
                assert_eq!(shell.workspace.active, Some(active));
                assert_eq!(shell.workspace.tabs.len(), 2);
            })
            .unwrap();
        assert!(visual.debug_bounds("project-rail-frame").is_some());
    }

    #[gpui::test]
    fn settings_nav_has_search_on_top_and_back_at_the_bottom(cx: &mut TestAppContext) {
        cx.update(super::super::bind_keys);
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = window(cx);
        window
            .update(cx, |shell, w, cx| shell.focus_active(w, cx))
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.simulate_keystrokes("cmd-,");
        visual.run_until_parked();
        let back = visual.debug_bounds("settings-nav-back").unwrap();
        let search = visual.debug_bounds("settings-search").unwrap();
        let general = visual.debug_bounds("settings-nav-general").unwrap();
        let header = visual.debug_bounds("settings-header").unwrap();
        assert!(
            search.bottom() <= general.top(),
            "search heads the nav, above the pages"
        );
        assert!(general.bottom() <= back.top(), "Back sits below the pages");
        assert!(search.right() <= header.left(), "search lives in the nav");
        // Classic's settings fill the project rail, which stays: the
        // sidebar toggle steps aside and Toggle Sidebar leaves the nav.
        visual.simulate_keystrokes("cmd-b");
        visual.run_until_parked();
        assert!(visual.debug_bounds("settings-nav-general").is_some());
        window
            .update(visual, |shell, _, _| assert!(shell.settings.is_some()))
            .unwrap();
    }

    #[gpui::test]
    fn native_setting_edits_persist_and_theme_switches_live(cx: &mut TestAppContext) {
        let (window, _, _) = window(cx);
        window
            .update(cx, |shell, w, cx| {
                shell.open_settings(Section::Appearance, w, cx)
            })
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        let light = visual.debug_bounds("settings-theme-light").unwrap();
        visual.simulate_click(light.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.workspace.preferences.theme, "light");
                let saved = shell.latest_state.lock().unwrap().clone();
                let restored: Workspace = serde_json::from_str(&saved).unwrap();
                assert_eq!(restored.preferences.theme, "light");
                assert!(
                    content(1.).l < 0.3,
                    "the native text ink switched to the light palette"
                );
            })
            .unwrap();
        let glass = visual
            .debug_bounds("settings-toggle-main-pane-glass")
            .unwrap();
        assert!(glass.size.width > px(0.));
        let dark = visual.debug_bounds("settings-theme-dark").unwrap();
        visual.simulate_click(dark.center(), Default::default());
        visual.run_until_parked();
    }

    #[gpui::test]
    fn shortcut_recording_rebinds_native_settings_and_reset_restores_it(cx: &mut TestAppContext) {
        cx.update(crate::input::bind);
        cx.update(super::super::bind_keys);
        let (window, _, _) = window(cx);
        window
            .update(cx, |shell, w, cx| {
                shell.open_settings(Section::Keybindings, w, cx)
            })
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        let recorder = visual.debug_bounds("shortcut-App: Settings").unwrap();
        visual.simulate_click(recorder.center(), Default::default());
        visual.simulate_keystrokes("cmd-k");
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                assert!(
                    !shell
                        .workspace
                        .preferences
                        .keybindings
                        .contains_key("App: Settings"),
                    "a default shortcut cannot be claimed twice"
                )
            })
            .unwrap();
        visual.simulate_keystrokes("cmd-alt-y");
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                assert!(
                    shell.workspace.preferences.keybindings["App: Settings"]
                        .as_ref()
                        .unwrap()
                        .ends_with('y')
                )
            })
            .unwrap();
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| assert!(shell.settings.is_none()))
            .unwrap();
        visual.simulate_keystrokes("cmd-,");
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                assert!(shell.settings.is_none(), "old chord is removed")
            })
            .unwrap();
        visual.simulate_keystrokes("cmd-alt-y");
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                assert!(
                    shell.settings.is_some(),
                    "the newly recorded chord dispatches the native action"
                )
            })
            .unwrap();
        window
            .update(visual, |shell, _, cx| {
                shell.select_settings(Section::Keybindings, cx)
            })
            .unwrap();
        visual.run_until_parked();
        let reset = visual.debug_bounds("reset-shortcut-App: Settings").unwrap();
        visual.simulate_click(reset.center(), Default::default());
        visual.run_until_parked();
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        visual.simulate_keystrokes("cmd-,");
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                assert!(
                    shell.settings.is_some(),
                    "reset restores the native default shortcut"
                )
            })
            .unwrap();
    }
}
