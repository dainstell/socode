//! Sprint mode in the shell (docs/native/sprint-board.md): the board's
//! view, made when the mode is first shown and told which project is in
//! front and whether it is on screen; a rail with the sprints and the mode
//! bar beside it; and the board's events. "Start" on a card arrives at
//! [`Shell::start_sprint_card`], which opens the Start dialog
//! (`shell/start_card.rs`).
//!
//! Sprint mode is the project's: the mode bar shows it only while the
//! project in front has a sprint board, a binding in its settings file or
//! a board picked for it, and has not hidden it ([`Shell::bar_modes`]).
//! Without it the same view opens as a Dev tab (`AppView::Sprint`);
//! [`Shell::open_sprint_board`] picks. The My sprint panel
//! (`sprint_board::my_sprint`) is a right panel tab kept here too.
use super::*;
use crate::code_shell::panel_tabs::{self, PanelTab};
use crate::modes::AppMode;
use crate::right_panel::{ExtraTab, RightTab};
use crate::sprint_board::{
    self, SprintBoardView,
    my_sprint::{self, MySprint},
    send_to_kanban::{DialogEvent, SendCard, SendDialog},
};

pub(super) struct SprintMode {
    pub(super) view: Entity<SprintBoardView>,
    _events: Subscription,
    _send: Subscription,
}

/// The My sprint panel's view, made when first shown.
pub(super) struct MySprintPanel {
    pub(super) view: Entity<MySprint>,
    _events: Subscription,
}

/// The open "Send to my kanban" picker or its confirmation.
pub(super) struct OpenSend {
    pub view: Entity<SendDialog>,
    _events: Subscription,
}

impl Shell {
    pub(super) fn ensure_sprint_board(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SprintBoardView> {
        if let Some(mode) = &self.sprint_board {
            return mode.view.clone();
        }
        let prefs = self.workspace.sprint.clone();
        let view = cx.new(|cx| SprintBoardView::new(prefs, cx));
        let events = cx.subscribe_in(
            &view,
            window,
            |this, _, event: &sprint_board::Event, window, cx| match event {
                sprint_board::Event::StartCard { item_id, board_id } => {
                    this.start_sprint_card(item_id.clone(), board_id.clone(), window, cx)
                }
                sprint_board::Event::OpenIntegrations => {
                    this.open_settings(crate::settings::Section::Integrations, window, cx)
                }
                sprint_board::Event::PrefsChanged(prefs) => this.sprint_prefs_changed(prefs, cx),
            },
        );
        let send = cx.subscribe_in(&view, window, |this, _, card: &SendCard, window, cx| {
            this.open_send_to_kanban(card.clone(), window, cx)
        });
        self.sprint_board = Some(SprintMode {
            view: view.clone(),
            _events: events,
            _send: send,
        });
        view
    }

    /// Whether `project` has a sprint board: one picked for it, or a
    /// binding in its settings file (read once per project; Settings →
    /// Integrations saving one reads it again).
    pub(super) fn project_has_sprint_board(&self, project: &str) -> bool {
        if project.is_empty() {
            return false;
        }
        if self.workspace.sprint.boards.contains_key(project) {
            return true;
        }
        if let Some(bound) = self.sprint_bindings.borrow().get(project) {
            return *bound;
        }
        let bound =
            socode_core::integrations::writeback::find_config(std::path::Path::new(project))
                .and_then(|(_, config)| config.into_binding())
                .is_some_and(|(_, binding)| !binding.board.is_empty());
        (self.sprint_bindings.borrow_mut()).insert(project.to_owned(), bound);
        bound
    }

    /// Whether the mode bar shows Sprint for the project in front.
    pub(super) fn sprint_on_bar(&self) -> bool {
        let project = &self.workspace.project;
        self.project_has_sprint_board(project) && !self.workspace.sprint.hidden.contains(project)
    }

    /// The mode bar's buttons for the project in front, in order.
    pub(super) fn bar_modes(&self) -> Vec<AppMode> {
        self.workspace.mode_bar.for_project(self.sprint_on_bar())
    }

    /// A project's settings file changed: whether projects have a sprint
    /// board is read again.
    pub(super) fn sprint_bindings_changed(&mut self, cx: &mut Context<Self>) {
        self.sprint_bindings.borrow_mut().clear();
        self.invalidate_chrome(cx);
        cx.notify();
    }

    /// Sprint mode on screen for a project without it (another project came
    /// to the front, or its board went away): the bar's first mode instead.
    pub(super) fn sync_sprint_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.mode != AppMode::Sprint || self.sprint_on_bar() {
            return;
        }
        cx.defer_in(window, |this, window, cx| {
            if this.workspace.mode == AppMode::Sprint && !this.sprint_on_bar() {
                this.mode_slide = None;
                let first = this.bar_modes()[0];
                this.set_mode(first, window, cx);
            }
        });
    }

    /// "Hide Sprint" in the mode menu: for the project in front only.
    pub(super) fn hide_sprint_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.workspace.project.clone();
        if project.is_empty() || !self.workspace.sprint.hidden.insert(project) {
            return;
        }
        self.persist(cx);
        if self.workspace.mode == AppMode::Sprint {
            self.mode_slide = None;
            let first = self.bar_modes()[0];
            self.set_mode(first, window, cx);
        }
    }

    /// "Show Sprint" in the mode menu: back on the bar for the project in
    /// front, or, without a board, the board's Dev tab to pick one.
    pub(super) fn show_sprint_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.workspace.project.clone();
        self.workspace.sprint.hidden.remove(&project);
        if !self.workspace.mode_bar.shown.contains(&AppMode::Sprint) {
            self.workspace.mode_bar.show(AppMode::Sprint);
        }
        self.persist(cx);
        if !self.project_has_sprint_board(&project) {
            self.open_sprint_board(window, cx);
        }
    }

    /// The board's choices changed: saved, and the My sprint panel follows
    /// them. Whether the panel is shown, and where Sprint mode is hidden,
    /// are the shell's own.
    fn sprint_prefs_changed(&mut self, prefs: &sprint_board::SprintPrefs, cx: &mut Context<Self>) {
        let panel = self.workspace.sprint.panel;
        let hidden = std::mem::take(&mut self.workspace.sprint.hidden);
        self.workspace.sprint = prefs.clone();
        self.workspace.sprint.panel = panel;
        self.workspace.sprint.hidden = hidden;
        // A board picked for a project puts Sprint on its bar.
        self.invalidate_chrome(cx);
        if let Some(open) = &self.my_sprint {
            let prefs = self.workspace.sprint.clone();
            open.view.update(cx, |view, cx| view.set_prefs(prefs, cx));
        }
        self.persist(cx);
    }

    /// "Open Sprint board" from anywhere: Sprint mode when the project's
    /// mode bar shows it, else the board as a Dev tab of the project in front.
    pub(super) fn open_sprint_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bar_modes().contains(&AppMode::Sprint) {
            self.set_mode(AppMode::Sprint, window, cx);
            return;
        }
        if self.workspace.mode != AppMode::Dev {
            self.set_mode(AppMode::Dev, window, cx);
        }
        self.open_sprint_tab(window, cx);
    }

    /// "Sprint: Refresh": the board and the My sprint panel ask the tracker.
    pub(super) fn refresh_sprint(&mut self, cx: &mut Context<Self>) {
        if let Some(mode) = &self.sprint_board {
            mode.view.update(cx, |board, cx| board.refresh(cx));
        }
        if let Some(open) = &self.my_sprint {
            open.view.update(cx, |view, cx| view.refresh(cx));
        }
    }

    /// The board, pointed at the project in front and marked on screen.
    pub(super) fn sync_sprint_board(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SprintBoardView> {
        let view = self.ensure_sprint_board(window, cx);
        let data_dir = crate::runtime::locked(&self.store)
            .ok()
            .and_then(|store| store.data_dir().map(std::path::Path::to_path_buf));
        let project = (!self.workspace.project.is_empty())
            .then(|| std::path::PathBuf::from(&self.workspace.project));
        view.update(cx, |board, cx| {
            board.set_context(data_dir, project, cx);
            board.set_visible(true, cx);
        });
        view
    }

    pub(super) fn enter_sprint_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.sync_sprint_board(window, cx);
        window.focus(&view.focus_handle(cx), cx);
    }

    pub(super) fn left_sprint_mode(&mut self, cx: &mut Context<Self>) {
        if let Some(mode) = &self.sprint_board {
            mode.view
                .update(cx, |board, cx| board.set_visible(false, cx));
        }
    }

    fn ensure_my_sprint(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<MySprint> {
        if let Some(open) = &self.my_sprint {
            return open.view.clone();
        }
        let prefs = self.workspace.sprint.clone();
        let data_dir = crate::runtime::locked(&self.store)
            .ok()
            .and_then(|store| store.data_dir().map(std::path::Path::to_path_buf));
        let view = cx.new(|cx| MySprint::new(prefs, data_dir, cx));
        let events = cx.subscribe_in(
            &view,
            window,
            |this, _, event: &my_sprint::Event, window, cx| match event {
                my_sprint::Event::StartCard { item_id, board_id } => {
                    this.start_sprint_card(item_id.clone(), board_id.clone(), window, cx)
                }
                my_sprint::Event::OpenBoard => this.open_sprint_board(window, cx),
                my_sprint::Event::OpenIntegrations => {
                    this.open_settings(crate::settings::Section::Integrations, window, cx)
                }
                my_sprint::Event::Hide => this.hide_my_sprint(cx),
            },
        );
        self.my_sprint = Some(MySprintPanel {
            view: view.clone(),
            _events: events,
        });
        view
    }

    /// Puts the My sprint tab in the right panel's strip, and selects it
    /// (opening the panel) when `reveal`.
    pub(super) fn show_my_sprint(
        &mut self,
        reveal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.ensure_my_sprint(window, cx);
        let project = (!self.workspace.project.is_empty())
            .then(|| std::path::PathBuf::from(&self.workspace.project));
        view.update(cx, |view, cx| view.set_project(project, cx));
        if !panel_tabs::is_shown(my_sprint::TAB, cx) {
            let weak = cx.weak_entity();
            let focus = view.focus_handle(cx);
            panel_tabs::show(
                PanelTab {
                    id: my_sprint::TAB,
                    title: "My sprint",
                    icon: "kanban",
                    view: view.into(),
                    focus: Some(focus),
                    closable: true,
                    // A middle click on the tab hides the panel for good.
                    on_close: Some(std::rc::Rc::new(move |cx: &mut App| {
                        let weak = weak.clone();
                        cx.defer(move |cx| {
                            let _ = weak.update(cx, |this, cx| {
                                if this.workspace.sprint.panel {
                                    this.workspace.sprint.panel = false;
                                    this.persist(cx);
                                }
                            });
                        });
                    })),
                },
                cx,
            );
        }
        if !self.workspace.sprint.panel {
            self.workspace.sprint.panel = true;
            self.persist(cx);
        }
        if reveal {
            // The right panel learns of the tab once the registry settles.
            window.defer(cx, |window, cx| {
                panel_tabs::reveal(my_sprint::TAB, window, cx);
            });
        }
    }

    /// Takes the My sprint tab out of the right panel.
    pub(super) fn hide_my_sprint(&mut self, cx: &mut Context<Self>) {
        if self.workspace.sprint.panel {
            self.workspace.sprint.panel = false;
            self.persist(cx);
        }
        panel_tabs::remove(my_sprint::TAB, cx);
        if let Some(open) = &self.my_sprint {
            open.view.update(cx, |view, cx| view.set_visible(false, cx));
        }
    }

    /// Whether the My sprint tab is the right panel's open tab on screen.
    fn my_sprint_in_front(&self, cx: &App) -> bool {
        self.workspace.mode == AppMode::Dev
            && self.settings.is_none()
            && self.workspace.right_panel_open
            && (self.right_panel.as_ref())
                .is_some_and(|p| p.read(cx).tab() == RightTab::Extra(ExtraTab(my_sprint::TAB)))
    }

    /// "Sprint: Toggle My Sprint Panel": shows and selects the panel, or
    /// hides it when it is in front already.
    pub(super) fn toggle_my_sprint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if panel_tabs::is_shown(my_sprint::TAB, cx) && self.my_sprint_in_front(cx) {
            self.hide_my_sprint(cx);
        } else {
            if self.workspace.mode != AppMode::Dev {
                self.set_mode(AppMode::Dev, window, cx);
            }
            self.show_my_sprint(true, window, cx);
        }
        cx.notify();
    }

    /// Each frame: the panel saved as shown comes back once, and follows
    /// the project in front and whether its tab is on screen.
    pub(super) fn sync_my_sprint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.sprint.panel && self.my_sprint.is_none() {
            cx.defer_in(window, |this, window, cx| {
                if this.workspace.sprint.panel && this.my_sprint.is_none() {
                    this.show_my_sprint(false, window, cx);
                }
            });
            return;
        }
        let Some(view) = self.my_sprint.as_ref().map(|open| open.view.clone()) else {
            return;
        };
        let project = (!self.workspace.project.is_empty())
            .then(|| std::path::PathBuf::from(&self.workspace.project));
        let visible = self.my_sprint_in_front(cx);
        view.update(cx, |view, cx| {
            view.set_project(project, cx);
            view.set_visible(visible, cx);
        });
    }

    /// "Start" (or "Continue") on a card of the Sprint board: the chat
    /// already working on it, else the Start dialog (`shell/start_card.rs`).
    pub(super) fn start_sprint_card(
        &mut self,
        item_id: String,
        board_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_card_from_board(item_id, board_id, window, cx);
    }

    /// "Send to my kanban…" on a card: the picker of kanban notes. The
    /// Notes view saves first, so its open note cannot overwrite the card.
    pub(super) fn open_send_to_kanban(
        &mut self,
        card: SendCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(notes) = &self.notes {
            notes.update(cx, |notes, cx| notes.flush(cx));
        }
        let project = Some(self.workspace.project.clone());
        let store = self.store.clone();
        let view = cx.new(|cx| SendDialog::new(store, card, project, cx));
        let events =
            cx.subscribe_in(
                &view,
                window,
                |this, _, event: &DialogEvent, window, cx| match event {
                    DialogEvent::Sent(note) => {
                        if let Some(notes) = &this.notes {
                            notes.update(cx, |notes, cx| {
                                notes.reload_note(note, cx);
                            });
                        }
                    }
                    DialogEvent::Open(note) => {
                        this.send_kanban = None;
                        this.open_kanban_note(note.clone(), window, cx);
                    }
                    DialogEvent::Close => {
                        this.send_kanban = None;
                        cx.notify();
                    }
                },
            );
        window.focus(&view.focus_handle(cx), cx);
        self.send_kanban = Some(OpenSend {
            view,
            _events: events,
        });
        cx.notify();
    }

    /// Dev mode with Notes in front, showing the note `id`.
    pub(super) fn open_kanban_note(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_mode(crate::modes::AppMode::Dev, window, cx);
        self.open_notes(window, cx);
        if let Some(notes) = &self.notes {
            notes.update(cx, |notes, cx| notes.open_note(id, cx));
        }
        cx.notify();
    }

    /// The picker over everything, or the confirmation at the bottom.
    pub(super) fn send_kanban_overlay(&self, cx: &App) -> Option<AnyElement> {
        let open = self.send_kanban.as_ref()?;
        Some(if open.view.read(cx).done() {
            div()
                .absolute()
                .bottom(px(24.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(open.view.clone())
                .into_any_element()
        } else {
            div()
                .absolute()
                .inset_0()
                .child(open.view.clone())
                .into_any_element()
        })
    }

    /// Sprint mode's page in the rail while the rail slides past it.
    pub(super) fn sprint_rail_body(&mut self, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        match (&self.sprint_board, compact) {
            (Some(mode), false) => mode.view.update(cx, |board, cx| board.rail(cx)),
            _ => div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .child(icon("kanban", 20.).text_color(content(0.5)))
                .when(!compact, |d| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .text_color(content(0.5))
                            .child("Sprint"),
                    )
                })
                .into_any_element(),
        }
    }

    /// Sprint mode on screen: a rail with the sprints and the mode bar,
    /// and the board on an inset card.
    pub(super) fn sprint_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = self.sync_sprint_board(window, cx);
        let bar = self.mode_bar(false, cx);
        let catcher = self.mode_swipe_catcher(cx).into_any_element();
        let width = self.workspace.sidebar_width;
        let list = view.update(cx, |board, cx| board.rail(cx));
        let rail = div()
            .relative()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                titlebar_drag_area()
                    .w_full()
                    .h(px(TITLE_BAR_HEIGHT))
                    .flex_shrink_0(),
            )
            .child(
                div()
                    .px_3()
                    .pb_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon("kanban", 16.).text_color(content(0.7)))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(content(0.9))
                            .child("Sprint"),
                    ),
            )
            .child(div().flex_1().min_h_0().child(list))
            .child(div().py_2().pl(px(6.)).pr_2().flex_shrink_0().child(bar))
            .child(catcher);
        let card = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .overflow_hidden()
            .rounded(px(10.))
            .border_1()
            .border_color(content(0.08))
            .bg(inset_pane_fill())
            .child(view);
        let handle = div()
            .id("sprint-mode-rail-resize")
            .absolute()
            .top_0()
            .left(px(width - 2.))
            .w(px(4.))
            .h_full()
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.resize = Some((event.position.x, this.workspace.sidebar_width));
                    cx.stop_propagation();
                }),
            );
        div()
            .debug_selector(|| "sprint-mode".into())
            .relative()
            .flex_1()
            .min_h_0()
            .size_full()
            .flex()
            .child(rail)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .pt(px(8.))
                    .pr(px(8.))
                    .pb(px(8.))
                    .flex()
                    .child(card),
            )
            .child(handle)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use crate::modes::AppMode;
    use gpui::{TestAppContext, VisualTestContext};

    #[gpui::test]
    fn sprint_mode_shows_the_cached_board_and_a_session_opens_in_dev(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, session) = super::super::tests::window(cx);
        let seeded = crate::sprint_board::tests::seed();
        let (data, project) = (seeded.data_dir(), seeded.project_dir());
        window
            .update(cx, |shell, window, cx| {
                assert!(!shell.workspace.mode_bar.shown.contains(&AppMode::Sprint));
                assert!(shell.workspace.mode_bar.show(AppMode::Sprint));
                // The board follows the project in front.
                shell.workspace.project = project.to_string_lossy().into_owned();
                shell.set_mode(AppMode::Sprint, window, cx);
                assert_eq!(shell.workspace.mode, AppMode::Sprint);
                let view = shell.sprint_board.as_ref().unwrap().view.clone();
                view.update(cx, |board, cx| {
                    board.set_context(Some(data), Some(project), cx)
                });
            })
            .unwrap();
        cx.run_until_parked();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        visual.refresh().unwrap();
        for selector in [
            "sprint-mode",
            "sprint-board",
            "sprint-card-1",
            "sprint-rail",
            "mode-bar",
        ] {
            assert!(visual.debug_bounds(selector).is_some(), "{selector}");
        }
        assert!(
            visual.debug_bounds("sprint-rail-0").is_some(),
            "the rail lists sprints"
        );
        window
            .update(visual, |shell, window, cx| {
                shell.open(session, window, cx);
                assert_eq!(shell.workspace.mode, AppMode::Dev);
                let view = shell.sprint_board.as_ref().unwrap().view.clone();
                assert!(!view.read(cx).visible);
            })
            .unwrap();
    }

    /// Runs the palette's command `id` as the palette would.
    fn run_command(window: gpui::WindowHandle<super::Shell>, cx: &mut VisualTestContext, id: &str) {
        // Actions reach the shell from what has focus in the drawn tree.
        window
            .update(cx, |shell, window, cx| shell.focus_workspace(window, cx))
            .unwrap();
        cx.run_until_parked();
        cx.refresh().unwrap();
        window
            .update(cx, |shell, window, cx| {
                let items = shell.action_catalog(window, cx);
                let item = items
                    .iter()
                    .find(|item| item.id.as_ref() == id)
                    .unwrap_or_else(|| panic!("{id} is in the palette"));
                (item.run)(window, cx);
            })
            .unwrap();
        cx.run_until_parked();
    }

    #[gpui::test]
    fn open_board_is_a_dev_tab_where_sprint_is_hidden_and_the_mode_otherwise(
        cx: &mut TestAppContext,
    ) {
        use crate::workspace::{AppView, TitleTab, Workspace};
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = super::super::tests::window(cx);
        let seeded = crate::sprint_board::tests::seed();
        let (data, project) = (seeded.data_dir(), seeded.project_dir());
        let path = project.to_string_lossy().into_owned();
        window
            .update(cx, |shell, _, _| {
                shell.workspace.add_project(&path);
                shell.workspace.project = path.clone();
                // The project has hidden Sprint from its bar.
                shell.workspace.sprint.hidden.insert(path.clone());
                assert!(!shell.bar_modes().contains(&AppMode::Sprint));
            })
            .unwrap();
        cx.run_until_parked();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        run_command(window, visual, "Sprint: Open Board");
        let tab = TitleTab::App(AppView::Sprint);
        let pane = window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.workspace.mode, AppMode::Dev);
                assert_eq!(shell.focused_view(), Some(&tab));
                let view = shell.sprint_board.as_ref().expect("the board").view.clone();
                view.update(cx, |board, cx| {
                    board.set_context(Some(data.clone()), Some(project.clone()), cx)
                });
                shell.workspace.active.unwrap()
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        for selector in ["sprint-board", "sprint-card-1"] {
            assert!(visual.debug_bounds(selector).is_some(), "{selector}");
        }
        assert!(visual.debug_bounds("sprint-mode").is_none());
        // Opening it again shows the same tab.
        window
            .update(visual, |shell, window, cx| {
                shell.open_notes(window, cx);
                assert_ne!(shell.workspace.active, Some(pane));
            })
            .unwrap();
        run_command(window, visual, "Sprint: Open Board");
        window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.workspace.active, Some(pane));
                let tabs = (shell.workspace.view_panes.values())
                    .filter(|view| **view == tab)
                    .count();
                assert_eq!(tabs, 1);
                assert!(shell.sprint_board.as_ref().unwrap().view.read(cx).visible);
                // The tab is saved and comes back.
                let json = shell.workspace.clone().saved_json();
                let sessions: Vec<(i64, String)> = (shell.session_summaries.values())
                    .map(|s| (s.id, s.cwd.clone()))
                    .collect();
                let restored = Workspace::restore(Some(&json), &sessions, &path);
                assert_eq!(restored.view_panes.get(&pane), Some(&tab));
            })
            .unwrap();
        // With Sprint on the bar, the command switches to the mode.
        window
            .update(visual, |shell, window, cx| {
                shell.show_sprint_mode(window, cx);
                assert!(shell.bar_modes().contains(&AppMode::Sprint));
            })
            .unwrap();
        run_command(window, visual, "Sprint: Open Board");
        window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.workspace.mode, AppMode::Sprint);
            })
            .unwrap();
    }

    #[gpui::test]
    fn my_sprint_lists_my_cards_and_start_opens_the_start_dialog(cx: &mut TestAppContext) {
        use crate::code_shell::panel_tabs;
        use crate::sprint_board::my_sprint::{Event, TAB};
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = super::super::tests::window(cx);
        let seeded = crate::sprint_board::tests::seed();
        let (data, project) = (seeded.data_dir(), seeded.project_dir());
        let path = project.to_string_lossy().into_owned();
        window
            .update(cx, |shell, _, _| {
                // The panel follows the project in front.
                shell.workspace.add_project(&path);
                shell.workspace.project = path;
            })
            .unwrap();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        run_command(window, visual, "Sprint: Toggle My Sprint Panel");
        let view = window
            .update(visual, |shell, _, cx| {
                assert!(shell.workspace.sprint.panel, "remembered as shown");
                assert!(panel_tabs::is_shown(TAB, cx));
                let view = shell.my_sprint.as_ref().expect("the panel").view.clone();
                view.update(cx, |view, cx| view.set_context(data, Some(project), cx));
                view
            })
            .unwrap();
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                let ids: Vec<String> = (view.read(cx).my_cards().iter())
                    .map(|c| c.id.clone())
                    .collect();
                assert_eq!(ids, ["1", "3"]);
                // A board moving its lanes or picking a board reaches the
                // panel, and never hides it.
                let mut prefs = shell.workspace.sprint.clone();
                prefs.panel = false;
                prefs.backlog = true;
                shell.sprint_prefs_changed(&prefs, cx);
                assert!(shell.workspace.sprint.panel && shell.workspace.sprint.backlog);
                // "Start" goes through `start_sprint_card` to the dialog,
                // seeded with the panel's card.
                view.update(cx, |_, cx| {
                    cx.emit(Event::StartCard {
                        item_id: "1".into(),
                        board_id: "201".into(),
                    })
                });
            })
            .unwrap();
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                let dialog = shell.start_card.as_ref().expect("the Start dialog");
                let (name, _) = dialog.view.read(cx).preview();
                assert!(name.contains("FixLoginRedirect"), "{name}");
                shell.start_card = None;
                shell.hide_my_sprint(cx);
                assert!(!shell.workspace.sprint.panel);
                assert!(!panel_tabs::is_shown(TAB, cx));
            })
            .unwrap();
    }

    #[gpui::test]
    fn sprint_is_on_the_bar_of_projects_with_a_board_only(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = super::super::tests::window(cx);
        let seeded = crate::sprint_board::tests::seed();
        let bound = seeded.project_dir().to_string_lossy().into_owned();
        let plain = tempfile::tempdir().unwrap();
        let plain = plain.path().to_string_lossy().into_owned();
        window
            .update(cx, |shell, window, cx| {
                shell.workspace.project = plain.clone();
                assert!(!shell.bar_modes().contains(&AppMode::Sprint));
                // A project whose settings file binds a board has the mode.
                shell.workspace.project = bound.clone();
                assert_eq!(shell.bar_modes().last(), Some(&AppMode::Sprint));
                shell.set_mode(AppMode::Sprint, window, cx);
                assert_eq!(shell.workspace.mode, AppMode::Sprint);
                // Another project in front without a board leaves the mode.
                shell.workspace.project = plain.clone();
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, window, cx| {
                assert_eq!(shell.workspace.mode, AppMode::Dev);
                // A board picked for it puts the mode on its bar.
                shell.workspace.sprint.boards.insert(
                    plain.clone(),
                    crate::sprint_board::model::PickedBoard {
                        id: "9".into(),
                        name: "Tasks".into(),
                    },
                );
                assert!(shell.bar_modes().contains(&AppMode::Sprint));
                // Hiding it is the project's own.
                shell.hide_sprint_mode(window, cx);
                assert!(!shell.bar_modes().contains(&AppMode::Sprint));
                shell.workspace.project = bound.clone();
                assert!(shell.bar_modes().contains(&AppMode::Sprint));
            })
            .unwrap();
    }
}
