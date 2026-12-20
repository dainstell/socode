//! The project rail's tree view: a project row opens to list its sessions and
//! the terminals it holds, one compact row each. Everything here reads state
//! that already exists (summaries, the dock's terminal list); it loads no chat
//! and spawns no shell until a row is clicked.
use super::app_views::AppView;
use super::project_rail::{ProjectRailRow, RailTerminal};
use super::*;
use crate::settings::SidebarPlace;
use crate::workspace;
use gpui::Div;

/// Sessions listed under a project before "N more".
const MAX_SESSIONS: usize = 8;
/// How many more of them one click on "N more…" lists.
const MORE_STEP: usize = 10;
const CHILD_HEIGHT: f32 = 30.;
/// How far in a worktree's own sessions sit, against the project's 22px.
pub(super) const NESTED_INDENT: f32 = 38.;
/// The space between two projects' cards.
pub(super) const CARD_GAP: f32 = 6.;
/// How far a project's card sits in from the rail's edges, on both sides.
const CARD_INSET: f32 = 8.;
/// The padding of the rows a card holds, so their content clears its edges.
pub(super) const CARD_ROW_PADDING: f32 = 12.;
/// Horizontal insets of the selected worktree's framing plate, sitting inside
/// the project card and to the right of the project's tree thread.
const WORKTREE_PLATE_LEFT: f32 = 32.;
const WORKTREE_PLATE_RIGHT: f32 = CARD_INSET + 2.;

/// One row's slice of the selected worktree's framing plate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WorktreePlate {
    pub key: String,
    pub top: bool,
    pub bottom: bool,
}

fn is_worktree_child(row: &ProjectRailRow) -> bool {
    matches!(
        row,
        ProjectRailRow::WorktreeSession { .. }
            | ProjectRailRow::Subagent { nested: true, .. }
            | ProjectRailRow::Terminal { nested: true, .. }
            | ProjectRailRow::More {
                worktree: Some(_),
                ..
            }
    )
}
/// The apps a project's row offers: preference name, view, icon.
const PROJECT_APPS: [(&str, AppView, &str); 5] = [
    ("inbox", AppView::Inbox, "inbox"),
    ("notes", AppView::Notes, "note"),
    ("database", AppView::Database, "database"),
    ("api", AppView::Api, "api"),
    ("redis", AppView::Redis, "redis"),
];

/// A plain tooltip for the rail's app icons.
pub(super) struct RailTip(pub(super) SharedString);
impl Render for RailTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(pane_fill())
            .border_1()
            .border_color(content(0.15))
            .text_size(px(12.))
            .text_color(content(1.))
            .child(self.0.clone())
    }
}

impl Shell {
    /// The project rail always lists each project's sessions as a tree.
    pub(super) fn project_rail_tree_on(&self) -> bool {
        true
    }

    pub(super) fn project_rail_expanded(&self, path: &str) -> bool {
        self.project_rail_tree_on() && self.workspace.project_rail_expanded.contains(path)
    }

    pub(super) fn toggle_project_rail_expanded(&mut self, path: &str, cx: &mut Context<Self>) {
        if !self.workspace.project_rail_expanded.remove(path) {
            self.workspace.project_rail_expanded.insert(path.into());
        }
        self.persist(cx);
        self.projects_frame.update(cx, |_, cx| cx.notify());
    }

    /// Sessions, then terminals, of one project, as rail rows.
    pub(super) fn project_rail_children(&self, path: &str, cx: &App) -> Vec<ProjectRailRow> {
        self.project_rail_children_with(path, false, cx)
    }

    /// The tree's rows under an open project: its own sessions, its worktrees
    /// (each with the sessions and terminals working there), creations in
    /// progress, then its own terminals. Rows listed under a worktree are not
    /// listed again.
    pub(super) fn project_rail_tree_children(&self, path: &str, cx: &App) -> Vec<ProjectRailRow> {
        let rows = self.project_rail_children_with(path, true, cx);
        self.with_subagent_rows(rows, cx)
    }

    fn project_rail_children_with(
        &self,
        path: &str,
        worktrees: bool,
        cx: &App,
    ) -> Vec<ProjectRailRow> {
        let start = self
            .workspace
            .session_filters
            .time
            .start(socode_core::time::now_ms());
        let mut ids: Vec<i64> = self
            .order
            .iter()
            .copied()
            .filter(|id| {
                let summary = &self.session_metadata(*id, cx).summary;
                summary.cwd == path
                    && summary.has_messages
                    && !self.sidebar_hidden_sessions.contains(id)
                    && self.filter_session(*id, start, cx)
                    && !self
                        .monos
                        .as_ref()
                        .is_some_and(|m| m.read(cx).hidden_session(*id))
                    && !self.orchestration_worker(*id)
            })
            .collect();
        ids.sort_by_key(|id| {
            std::cmp::Reverse((self.session_metadata(*id, cx).summary.updated_at, *id))
        });
        let mut terminals: Vec<(RailTerminal, &str)> = self
            .workspace
            .docks
            .get(path)
            .map(|dock| {
                dock.terminals
                    .iter()
                    .enumerate()
                    .map(|(ix, cwd)| (RailTerminal::Dock(ix), cwd.as_str()))
                    .collect()
            })
            .unwrap_or_default();
        // Terminals pulled out of the dock live on their owner's project.
        let mut panes: Vec<(i64, &str)> = self
            .workspace
            .terminal_panes
            .iter()
            .filter(|(pane, t)| {
                self.workspace.tab_of(**pane).is_some()
                    && self
                        .session_summaries
                        .get(&t.owner)
                        .is_some_and(|owner| owner.cwd == path)
            })
            .map(|(pane, t)| (*pane, t.cwd.as_str()))
            .collect();
        panes.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
        terminals.extend(
            panes
                .into_iter()
                .map(|(pane, cwd)| (RailTerminal::Pane(pane), cwd)),
        );
        // Sessions and terminals working in a listed worktree go under its row.
        let worktree_rows = if worktrees {
            self.project_rail_worktree_rows(path, &mut ids, &mut terminals, cx)
        } else {
            Vec::new()
        };
        // Sessions filed in a folder go under its row, ahead of the rest.
        let folder_rows = self.project_rail_folder_rows(path, &mut ids);
        let (hidden, extra) = self.rail_listed(&mut ids, path, MAX_SESSIONS, cx);
        let more = hidden > 0 || extra > 0;

        let project = path.to_owned();
        let total = folder_rows.len()
            + ids.len()
            + usize::from(more)
            + worktree_rows.len()
            + terminals.len();
        let mut rows = Vec::with_capacity(total);
        let last = |n: usize| n + 1 == total;
        for mut row in folder_rows {
            if last(rows.len()) {
                super::project_rail_worktrees::mark_last(&mut row);
            }
            rows.push(row);
        }
        for id in ids {
            rows.push(ProjectRailRow::Session {
                project: project.clone(),
                id,
                last: last(rows.len()),
            });
        }
        if more {
            rows.push(ProjectRailRow::More {
                project: project.clone(),
                hidden,
                extra,
                worktree: None,
                last: last(rows.len()),
            });
        }
        for mut row in worktree_rows {
            if last(rows.len()) {
                super::project_rail_worktrees::mark_last(&mut row);
            }
            rows.push(row);
        }
        for (source, _) in terminals {
            rows.push(ProjectRailRow::Terminal {
                project: project.clone(),
                source,
                nested: false,
                last: last(rows.len()),
            });
        }
        // An open project with nothing to list still opens to a way in.
        if rows.is_empty() && worktrees && !self.workspace.is_chats(path) {
            rows.push(ProjectRailRow::NewSession {
                project,
                last: true,
            });
        }
        rows
    }

    /// "New session" under a project that lists nothing else: a click
    /// starts a chat there.
    fn project_rail_new_session_row(
        &mut self,
        project: String,
        last: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ix = self.rail_index(&project);
        let target = project.clone();
        let button = self
            .project_rail_child_button(
                &project,
                ("rail-new-session", ix),
                "New session".into(),
                false,
            )
            .debug_selector(move || format!("rail-new-session-{ix}"))
            .text_color(content(0.5))
            .child(icon("add-01", 14.).text_color(content(0.5)))
            .child("New session")
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.workspace.project != target {
                    this.select_project(target.clone(), window, cx);
                }
                this.new_chat(cx);
            }));
        self.project_rail_child_frame(
            ("rail-new-session-row", ix).into(),
            &project,
            last,
            None,
            cx,
        )
        .child(button)
        .into_any_element()
    }

    /// In Classic with the tree rail, Inbox, Notes and Database open as tabs
    /// of the current project. Automations stays one global surface.
    pub(super) fn project_app_scope(&self, view: AppView) -> bool {
        self.project_rail_tree_on() && view != AppView::Automations
    }

    /// Opens one of a project's apps, switching to the project first.
    pub(super) fn open_project_app(
        &mut self,
        view: AppView,
        project: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.project != project {
            self.select_project(project, window, cx);
        }
        self.open_app(view, window, cx);
    }

    /// The project's apps and New session button as small icons beside its
    /// name, in tree mode, paired with whether any app icon is shown.
    pub(super) fn project_rail_app_icons(
        &mut self,
        project: &str,
        cx: &mut Context<Self>,
    ) -> Option<(AnyElement, bool)> {
        if !self.project_rail_tree_on() || self.workspace.is_chats(project) {
            return None;
        }
        let project = project.to_owned();
        let ix = self.rail_index(&project);
        let name = workspace::project_name(&project);
        let here = self.workspace.project == project;
        let mut icons = Vec::new();
        let shown = (self.workspace.preferences).sidebar_apps_in(SidebarPlace::Projects);
        for app in shown {
            let Some(&(app, view, glyph)) = PROJECT_APPS.iter().find(|(id, ..)| *id == app) else {
                continue;
            };
            let selected = here && self.active_app_view() == Some(view);
            let unread = view == AppView::Inbox
                && self
                    .inbox
                    .as_ref()
                    .is_some_and(|inbox| inbox.read(cx).unread_count_in(&project) > 0);
            let target = project.clone();
            icons.push(
                div()
                    .id(SharedString::from(format!("rail-app-{app}-{ix}")))
                    .debug_selector(move || format!("rail-app-{app}-{ix}"))
                    .role(Role::Button)
                    .aria_label(format!("{} of {name}", view.label()))
                    .aria_selected(selected)
                    .relative()
                    .size(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .cursor_pointer()
                    .when(selected, |d| d.bg(content(0.1)))
                    .hover(|s| s.bg(content(0.08)))
                    .child(icon(glyph, 13.).text_color(content(if selected { 0.9 } else { 0.55 })))
                    .when(unread, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(2.))
                                .right(px(2.))
                                .size(px(5.))
                                .rounded_full()
                                .bg(accent_color()),
                        )
                    })
                    .tooltip({
                        let label = view.label();
                        move |_, cx| cx.new(|_| RailTip(label.into())).into()
                    })
                    // Neither a drag of the project nor a click on its row.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_project_app(view, target.clone(), window, cx)
                    }))
                    .into_any_element(),
            );
        }
        let has_apps = !icons.is_empty();
        let new_session_target = project.clone();
        icons.push(
            div()
                .id(SharedString::from(format!("rail-project-new-session-{ix}")))
                .debug_selector(move || format!("rail-project-new-session-{ix}"))
                .role(Role::Button)
                .aria_label(format!("New in {name}"))
                .size(px(20.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .cursor_pointer()
                .hover(|s| s.bg(content(0.08)))
                .child(icon("plus", 13.).text_color(content(0.55)))
                .tooltip(crate::theme::tip("New…"))
                // Neither a drag of the project nor a click on its row.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_menu(
                        MenuTarget::ProjectNew {
                            path: new_session_target.clone(),
                        },
                        Anchor::Point(e.position()),
                        window,
                        cx,
                    );
                }))
                .into_any_element(),
        );
        Some((
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_px()
                .children(icons)
                .into_any_element(),
            has_apps,
        ))
    }

    /// One row's slice of its project's card: the plate behind a project and
    /// the rows under it, which sets it apart from its neighbours. The
    /// current project's card is the stronger one. `top` and `bottom` close
    /// the card; `inset` is the gap kept above it.
    pub(super) fn project_rail_card(
        &self,
        project: &str,
        top: bool,
        bottom: bool,
        inset: f32,
    ) -> Option<Div> {
        if !self.project_rail_tree_on() {
            return None;
        }
        let current = self.workspace.project == project;
        let offset = self.project_rail_project_offset(project);
        let ix = self.rail_index(project);
        let part = if top { "top" } else { "row" };
        Some(
            div()
                .debug_selector(move || format!("rail-card-{part}-{ix}"))
                .absolute()
                .left(px(CARD_INSET))
                .right(px(CARD_INSET))
                .top(px(inset + offset))
                .bottom(px(-offset))
                .bg(content(if current { 0.055 } else { 0.025 }))
                .border_color(content(if current { 0.14 } else { 0.07 }))
                .border_l_1()
                .border_r_1()
                .when(top, |d| d.rounded_t_lg().border_t_1())
                .when(bottom, |d| d.rounded_b_lg().border_b_1()),
        )
    }

    /// Whether `path` is the selected worktree of the current project.
    pub(super) fn worktree_selected_in_rail(&self, project: &str, path: &str) -> bool {
        self.workspace.project == project
            && self.worktree_focus.get(project).is_some_and(|f| {
                socode_core::files::path_key(&f.path) == socode_core::files::path_key(path)
            })
    }

    /// Plate slice for `self.project_rail_list.rows[ix]` when it belongs to the
    /// current project's selected worktree.
    fn worktree_plate_at(&self, ix: usize) -> Option<WorktreePlate> {
        let rows = &self.project_rail_list.rows;
        let row = rows.get(ix)?;
        let (header, key) = match row {
            ProjectRailRow::Worktree { path, .. } => (ix, path.clone()),
            ProjectRailRow::WorktreeSession { id, .. } => {
                let mut h = ix;
                while h > 0 && is_worktree_child(&rows[h]) {
                    h -= 1;
                }
                (h, format!("session-{id}"))
            }
            ProjectRailRow::Subagent {
                id, nested: true, ..
            } => {
                let mut h = ix;
                while h > 0 && is_worktree_child(&rows[h]) {
                    h -= 1;
                }
                (h, format!("subagent-{id}"))
            }
            ProjectRailRow::More {
                worktree: Some(path),
                ..
            } => {
                let mut h = ix;
                while h > 0 && is_worktree_child(&rows[h]) {
                    h -= 1;
                }
                (h, format!("more-{path}"))
            }
            ProjectRailRow::Terminal {
                project,
                source,
                nested: true,
                ..
            } => {
                let mut h = ix;
                while h > 0 && is_worktree_child(&rows[h]) {
                    h -= 1;
                }
                let key = match source {
                    RailTerminal::Dock(n) => format!("terminal-{project}-{n}"),
                    RailTerminal::Pane(pane) => format!("terminal-pane-{pane}"),
                };
                (h, key)
            }
            _ => return None,
        };
        let ProjectRailRow::Worktree { project, path, .. } = rows.get(header)? else {
            return None;
        };
        if !self.worktree_selected_in_rail(project, path) {
            return None;
        }
        let top = header == ix;
        let bottom = !rows.get(ix + 1).is_some_and(is_worktree_child);
        Some(WorktreePlate { key, top, bottom })
    }

    /// One row's slice of the selected worktree's plate: stronger than the
    /// project's card, framing the worktree row and every row listed under it.
    /// `top` and `bottom` close the plate; `last` leaves room for the project
    /// card's bottom border.
    fn project_rail_worktree_plate(&self, project: &str, plate: WorktreePlate, last: bool) -> Div {
        let offset = self.project_rail_project_offset(project);
        let part = match (plate.top, plate.bottom) {
            (true, true) => "only",
            (true, false) => "top",
            (false, false) => "row",
            (false, true) => "bottom",
        };
        let key = plate.key;
        div()
            .debug_selector(move || format!("rail-worktree-plate-{part}-{key}"))
            .absolute()
            .left(px(WORKTREE_PLATE_LEFT))
            .right(px(WORKTREE_PLATE_RIGHT))
            .top(px(offset))
            .bottom(px(if last { 1. - offset } else { -offset }))
            .bg(content(0.06))
            .border_color(content(0.2))
            .border_l_1()
            .border_r_1()
            .when(plate.top, |d| d.rounded_t_md().border_t_1())
            .when(plate.bottom, |d| d.rounded_b_md().border_b_1())
    }

    /// The frame every child row shares. A list item's root is placed by the
    /// list, so the drag offset goes on the button inside it.
    pub(super) fn project_rail_child_frame(
        &mut self,
        id: gpui::ElementId,
        project: &str,
        last: bool,
        plate: Option<WorktreePlate>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let frame = div()
            .id(id)
            .h(px(if last {
                CHILD_HEIGHT + 1.
            } else {
                CHILD_HEIGHT
            }))
            .px(px(CARD_ROW_PADDING))
            .w_full()
            .flex()
            .relative()
            .children(self.project_rail_card(project, false, last, 0.))
            .children(plate.map(|p| self.project_rail_worktree_plate(project, p, last)))
            .when(last, |d| d.pb_px());
        if last {
            let slot = self
                .project_rail_list
                .child_bounds
                .entry(project.to_owned())
                .or_default()
                .clone();
            let _ = cx;
            return frame.child(slot.probe());
        }
        frame
    }

    pub(super) fn project_rail_child_button(
        &self,
        project: &str,
        id: impl Into<gpui::ElementId>,
        label: String,
        selected: bool,
    ) -> gpui::Stateful<Div> {
        div()
            .id(id)
            .role(Role::TreeItem)
            .aria_label(label)
            .aria_selected(selected)
            .cursor_pointer()
            .h_full()
            .flex_1()
            .min_w_0()
            .relative()
            .top(px(self.project_rail_project_offset(project)))
            .ml(px(22.))
            .px_2()
            .rounded_md()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.))
            .text_color(content(if selected { 1. } else { 0.72 }))
            .when(selected, |d| d.bg(content(0.1)))
            .hover(|s| s.bg(content(0.08)).text_color(content(1.)))
            // The thread that ties a project's rows to it.
            .child(
                div()
                    .absolute()
                    .left(px(-7.))
                    .top(px(-1.))
                    .bottom(px(-1.))
                    .w(px(1.))
                    .bg(content(0.1)),
            )
    }

    pub(super) fn project_rail_child_row(
        &mut self,
        ix: usize,
        row: ProjectRailRow,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let plate = self.worktree_plate_at(ix);
        let project = match &row {
            ProjectRailRow::Session { project, .. }
            | ProjectRailRow::Terminal { project, .. }
            | ProjectRailRow::More { project, .. }
            | ProjectRailRow::Worktree { project, .. }
            | ProjectRailRow::WorktreeSession { project, .. }
            | ProjectRailRow::Folder { project, .. }
            | ProjectRailRow::PendingWorktree { project, .. }
            | ProjectRailRow::NewSession { project, .. }
            | ProjectRailRow::Subagent { project, .. } => project.clone(),
            _ => String::new(),
        };
        let element = match row {
            ProjectRailRow::Session { project, id, last } => {
                self.project_rail_session_row(project, id, last, false, None, cx)
            }
            ProjectRailRow::WorktreeSession { project, id, last } => {
                self.project_rail_session_row(project, id, last, true, plate, cx)
            }
            ProjectRailRow::Worktree {
                project,
                path,
                sessions,
                last,
            } => self.project_rail_worktree_row(project, path, sessions, last, plate, cx),
            ProjectRailRow::Folder {
                project,
                id,
                sessions,
                last,
            } => self.project_rail_folder_row(project, id, sessions, last, cx),
            ProjectRailRow::Subagent {
                project,
                session,
                id,
                nested,
                last,
            } => self.project_rail_subagent_row(project, session, id, nested, last, plate, cx),
            ProjectRailRow::PendingWorktree { project, id, last } => {
                self.project_rail_pending_worktree_row(project, id, last, cx)
            }
            ProjectRailRow::NewSession { project, last } => {
                self.project_rail_new_session_row(project, last, cx)
            }
            ProjectRailRow::Terminal {
                project,
                source,
                nested,
                last,
            } => self.project_rail_terminal_row(project, source, nested, last, plate, cx),
            ProjectRailRow::More {
                project,
                hidden,
                extra,
                worktree,
                last,
            } => self.project_rail_more_row(project, worktree, hidden, extra, last, plate, cx),
            _ => div().into_any_element(),
        };
        // A dragged project is raised above its neighbours; so are its rows.
        if self.project_rail_project_raised(&project) {
            gpui::deferred(element).with_priority(1).into_any()
        } else {
            element
        }
    }

    /// Keeps in `ids` (newest first) the sessions the tree lists under `key`,
    /// a project or worktree folder: the first `base`, those "N more…" added,
    /// and the one in front of the user or any working, so those always have
    /// their row. Other open tabs do not count: they pile up, and the list
    /// would grow with them. Returns how many are left out, and
    /// how many "N more…" added.
    pub(super) fn rail_listed(
        &self,
        ids: &mut Vec<i64>,
        key: &str,
        base: usize,
        cx: &App,
    ) -> (usize, usize) {
        let shown = &self.workspace.project_rail_sessions_shown;
        let extra = shown.get(key).copied().unwrap_or(0);
        let limit = base + extra;
        let active = self
            .workspace
            .active
            .map(|pane| self.workspace.session_for_pane(pane));
        let (mut seen, mut hidden) = (0, 0);
        ids.retain(|id| {
            seen += 1;
            let listed =
                seen <= limit || active == Some(*id) || self.session_metadata(*id, cx).busy;
            hidden += usize::from(!listed);
            listed
        });
        (hidden, extra)
    }

    /// "N more…" lists the next few sessions under `key`.
    fn show_more_rail_sessions(&mut self, key: &str, cx: &mut Context<Self>) {
        let shown = &mut self.workspace.project_rail_sessions_shown;
        *shown.entry(key.to_owned()).or_default() += MORE_STEP;
        self.persist(cx);
        self.projects_frame.update(cx, |_, cx| cx.notify());
    }

    /// "Show less" goes back to the tree's limit under `key`.
    fn show_fewer_rail_sessions(&mut self, key: &str, cx: &mut Context<Self>) {
        self.workspace.project_rail_sessions_shown.remove(key);
        self.persist(cx);
        self.projects_frame.update(cx, |_, cx| cx.notify());
    }

    /// "N more…" under a project, or under an open worktree, one step further
    /// in: it lists the next sessions in place, and "Show less" (once it has)
    /// takes them back.
    #[allow(clippy::too_many_arguments)]
    fn project_rail_more_row(
        &mut self,
        project: String,
        worktree: Option<String>,
        hidden: usize,
        extra: usize,
        last: bool,
        plate: Option<WorktreePlate>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let nested = worktree.is_some();
        let key = worktree.unwrap_or_else(|| project.clone());
        let n = super::project_rail_worktrees::ordinal(&key);
        let kind = if nested { "rail-worktree" } else { "rail" };
        let more_selector = format!("{kind}-more-{key}");
        let less_selector = format!("{kind}-less-{key}");
        let (more_key, less_key) = (key.clone(), key);
        let more = (hidden > 0).then(|| {
            self.project_rail_child_button(
                &project,
                (
                    if nested {
                        "rail-worktree-more-button"
                    } else {
                        "rail-more-button"
                    },
                    n,
                ),
                format!("{hidden} more sessions"),
                false,
            )
            .debug_selector(move || more_selector.clone())
            .when(nested, |d| d.ml(px(NESTED_INDENT)))
            .text_color(content(0.45))
            .child(format!("{hidden} more…"))
            .on_click(
                cx.listener(move |this, _, _, cx| this.show_more_rail_sessions(&more_key, cx)),
            )
        });
        let less = (extra > 0).then(|| {
            let id = (
                if nested {
                    "rail-worktree-less-button"
                } else {
                    "rail-less-button"
                },
                n,
            );
            // Alone on the row it takes the place of "N more…"; beside it, the
            // row's end.
            let button = if hidden > 0 {
                div()
                    .id(id)
                    .role(Role::Button)
                    .aria_label("Show fewer sessions")
                    .cursor_pointer()
                    .h_full()
                    .flex_shrink_0()
                    .relative()
                    .top(px(self.project_rail_project_offset(&project)))
                    .px_2()
                    .rounded_md()
                    .flex()
                    .items_center()
                    .text_size(px(12.))
                    .hover(|s| s.bg(content(0.08)).text_color(content(1.)))
            } else {
                self.project_rail_child_button(&project, id, "Show fewer sessions".into(), false)
                    .when(nested, |d| d.ml(px(NESTED_INDENT)))
            };
            button
                .debug_selector(move || less_selector.clone())
                .text_color(content(0.45))
                .child("Show less")
                .on_click(
                    cx.listener(move |this, _, _, cx| this.show_fewer_rail_sessions(&less_key, cx)),
                )
        });
        let frame = (
            if nested {
                "rail-worktree-more"
            } else {
                "rail-more"
            },
            n,
        );
        self.project_rail_child_frame(frame.into(), &project, last, plate, cx)
            .children(more)
            .children(less)
            .into_any_element()
    }

    fn rail_index(&self, project: &str) -> usize {
        self.workspace
            .projects
            .iter()
            .position(|p| p == project)
            .unwrap_or(0)
    }

    /// A session's row; `nested` when it is listed under one of the project's
    /// worktrees, one step further in.
    fn project_rail_session_row(
        &mut self,
        project: String,
        id: i64,
        last: bool,
        nested: bool,
        plate: Option<WorktreePlate>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (title, updated, provider, approval, working, archived) = {
            let meta = self.session_metadata(id, cx);
            (
                meta.display_title(),
                meta.summary.updated_at,
                meta.summary.provider.clone(),
                meta.needs_approval(),
                meta.responding() || meta.busy,
                meta.summary.archived,
            )
        };
        let done = self.unseen_finished.contains(&id);
        let rename = self.rename_field(id, session_groups::RenameHost::Rail, 13., cx);
        let subagents = self.subagent_disclosure(id, cx);
        // An open subagent view highlights its own row instead, when listed.
        let showing_subagent = subagents.is_some()
            && self.expanded_subagents.contains(&id)
            && (self.sessions.get(&id))
                .is_some_and(|view| view.read(cx).open_subagent_id(cx).is_some());
        let selected = !showing_subagent
            && self
                .workspace
                .active
                .map(|a| self.workspace.session_for_pane(a))
                == Some(id);
        // The row leads with what the agent is doing: working, waiting on
        // an answer, or finished and not yet seen; otherwise its provider.
        let mark = div()
            .id(("rail-session-mark", id as u64 as usize))
            .debug_selector(move || format!("rail-session-mark-{id}"))
            .size(px(14.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .role(Role::Image);
        let mark = if approval {
            mark.aria_label("Needs approval")
                .child(icon("alert-circle", 14.).text_color(rgb(0xfbbf24)))
        } else if working {
            // The shared mark spins on its own clock, so only it repaints.
            mark.aria_label("Working")
                .children(self.session_marks.get(&id).cloned())
        } else if done {
            mark.aria_label("Done, not yet seen")
                .child(icon("check-circle-2", 14.).text_color(rgb(0x2dd4bf)))
        } else {
            mark.child(crate::theme::provider_icon(&provider, 14.))
        };
        let status = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .text_size(px(11.))
            .text_color(content(0.4))
            .group_hover("rail-session-hover", |s| s.invisible())
            // What a code feature says the agent is at ("paused at views.py:43")
            // takes the place of the row's age.
            .child(match crate::code_shell::rail::status(id, cx) {
                Some(status) => div()
                    .debug_selector(move || format!("rail-session-status-{id}"))
                    .max_w(px(132.))
                    .truncate()
                    .text_color(content(0.6))
                    .child(status)
                    .into_any_element(),
                None => socode_core::time::relative(updated, socode_core::time::now_ms())
                    .into_any_element(),
            });
        let label = format!("{} {title}", if archived { "Unarchive" } else { "Archive" });
        let archive = div()
            .id(("rail-session-archive", id as u64 as usize))
            .debug_selector(move || format!("rail-archive-{id}"))
            .role(Role::Button)
            .aria_label(label)
            .group("rail-session-archive")
            .absolute()
            .right_0()
            .top(px(-3.))
            .size(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .invisible()
            .group_hover("rail-session-hover", |s| s.visible())
            .hover(|s| s.bg(content(0.12)))
            .opacity(if self.archiving.contains(&id) {
                0.4
            } else {
                1.
            })
            .child(
                icon("archive", 13.)
                    .group_hover("rail-session-archive", |s| s.text_color(content(1.))),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_archive(id, cx);
            }));
        self.project_rail_child_frame(
            ("rail-session-row", id as u64 as usize).into(),
            &project,
            last,
            plate,
            cx,
        )
        .child(
            self.project_rail_child_button(
                &project,
                ("rail-session", id as u64 as usize),
                format!("Session, {title}"),
                selected,
            )
            .group("rail-session-hover")
            .debug_selector(move || format!("rail-session-{id}"))
            .when(nested, |d| d.ml(px(NESTED_INDENT)))
            .child(mark)
            .map(|d| match rename {
                // While renamed, the field takes the title's place and
                // the row's trailing status and buttons.
                Some(field) => d.child(field),
                None => d
                    .child(
                        div()
                            .id(("rail-session-title", id as u64 as usize))
                            .debug_selector(move || format!("rail-session-title-{id}"))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .tooltip(crate::theme::tip(title.clone()))
                            .child(SharedString::from(title)),
                    )
                    .when_some(subagents, |d, (count, chevron)| {
                        d.child(count).child(chevron)
                    })
                    .child(
                        div()
                            .relative()
                            .flex_shrink_0()
                            .h(px(14.))
                            .flex()
                            .items_center()
                            .child(status)
                            .child(archive),
                    ),
            })
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    // The first click opened the session; a double click names
                    // it in place, as the title tab does.
                    if event.click_count() == 2 {
                        this.start_rename_in(
                            session_groups::RenameTarget::Session(id),
                            session_groups::RenameHost::Rail,
                            window,
                            cx,
                        );
                    } else {
                        this.open_main_agent(id, window, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.context_selection = !this.selected_sessions.contains(&id);
                    if this.context_selection {
                        this.selected_sessions.clear();
                        this.selected_sessions.insert(id);
                    }
                    this.open_menu(
                        MenuTarget::Session(id),
                        Anchor::Point(event.position),
                        window,
                        cx,
                    );
                    // Its Rename edits this row, not the sidebar's.
                    this.menu_rename_host = session_groups::RenameHost::Rail;
                }),
            ),
        )
        .into_any_element()
    }

    fn project_rail_terminal_row(
        &mut self,
        project: String,
        source: RailTerminal,
        nested: bool,
        last: bool,
        plate: Option<WorktreePlate>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (key, title, selected) = match &source {
            RailTerminal::Dock(ix) => {
                let title = self
                    .terminals
                    .get(&project)
                    .and_then(|t| t.get(*ix))
                    .map(|t| t.read(cx).title.clone())
                    .filter(|t| !t.is_empty())
                    .or_else(|| {
                        self.workspace
                            .docks
                            .get(&project)
                            .and_then(|d| d.terminals.get(*ix))
                            .map(|cwd| workspace::project_name(cwd))
                    })
                    .unwrap_or_else(|| "Terminal".into());
                (format!("{project}-{ix}"), title, false)
            }
            RailTerminal::Pane(pane) => {
                let title = self
                    .terminal_pane_views
                    .get(pane)
                    .map(|t| t.read(cx).title.clone())
                    .filter(|t| !t.is_empty())
                    .or_else(|| {
                        self.workspace
                            .terminal_panes
                            .get(pane)
                            .map(|t| workspace::project_name(&t.cwd))
                    })
                    .unwrap_or_else(|| "Terminal".into());
                (
                    format!("pane-{pane}"),
                    title,
                    !self.app_view_open() && self.workspace.active == Some(*pane),
                )
            }
        };
        let ix = self.rail_index(&project);
        let ordinal = match &source {
            RailTerminal::Dock(n) => *n,
            RailTerminal::Pane(p) => 1000 + p.unsigned_abs() as usize,
        };
        let button_id = ("rail-terminal", ix * 10_000 + ordinal);
        let target = project.clone();
        let click_source = source.clone();
        let selector = format!("rail-terminal-{key}");
        self.project_rail_child_frame(
            ("rail-terminal-row", ix * 10_000 + ordinal).into(),
            &project,
            last,
            plate,
            cx,
        )
        .child(
            self.project_rail_child_button(
                &project,
                button_id,
                format!("Terminal, {title}"),
                selected,
            )
            .debug_selector(move || selector.clone())
            .when(nested, |d| d.ml(px(NESTED_INDENT)))
            .child(
                div()
                    .size(px(14.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon("terminal", 13.).text_color(content(0.55))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(title)),
            )
            .on_click(cx.listener(move |this, _, window, cx| match &click_source {
                RailTerminal::Dock(ix) => this.focus_dock_terminal(&target, *ix, window, cx),
                RailTerminal::Pane(pane) => this.open_terminal_pane(*pane, window, cx),
            })),
        )
        .into_any_element()
    }

    /// Switch to `project` and show its dock on terminal `ix`.
    pub(super) fn focus_dock_terminal(
        &mut self,
        project: &str,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.project != project {
            self.select_project(project.to_owned(), window, cx);
        }
        if self.workspace.project != project {
            return;
        }
        let Some(dock) = self.workspace.docks.get_mut(project) else {
            return;
        };
        dock.active = ix.min(dock.terminals.len().saturating_sub(1));
        let (active, was_open) = (dock.active, dock.open);
        dock.open = true;
        self.dock_tab_scroll.scroll_to_item(active);
        self.ensure_terminals(project, cx);
        if !was_open {
            self.slide_dock(true, cx);
        }
        self.focus_terminal(window, cx);
        self.fit_sidebar(cx);
        self.persist(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::window;
    use super::*;
    use gpui::{TestAppContext, VisualTestContext, WindowHandle, size};

    fn tree(window: WindowHandle<Shell>, visual: &mut VisualTestContext, expanded: &[&str]) {
        visual.simulate_resize(size(px(1500.), px(900.)));
        window
            .update(visual, |shell, _, cx| {
                shell.workspace.classic_layout = true;
                shell.workspace.project_rail_open = true;
                shell.workspace.preferences.monos = false;
                shell.workspace.project_rail_expanded =
                    expanded.iter().map(|p| p.to_string()).collect();
                shell.invalidate_chrome(cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
    }

    #[gpui::test]
    fn the_compact_rails_three_buttons_work_without_a_sessions_column(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, session) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        window
            .update(visual, |shell, w, cx| shell.open(session, w, cx))
            .unwrap();
        tree(window, visual, &[]);
        window
            .update(visual, |shell, _, cx| {
                shell.workspace.project_rail_open = false;
                shell.workspace.right_panel_open = false;
                shell.invalidate_chrome(cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        let click = |visual: &mut VisualTestContext, id: &'static str| {
            let at = visual.debug_bounds(id).unwrap().center();
            visual.simulate_click(at, gpui::Modifiers::none());
            visual.run_until_parked();
        };
        let panel = |shell: &Shell, cx: &App| {
            (shell.workspace.right_panel_open)
                .then(|| shell.right_panel.as_ref().map(|panel| panel.read(cx).tab()))
                .flatten()
        };
        use crate::right_panel::RightTab;
        // Explorer and Changes are the right panel's tabs here.
        click(visual, "rail-workspace-files");
        window
            .update(visual, |shell, _, cx| {
                assert_eq!(panel(shell, cx), Some(RightTab::Files));
                assert!(!shell.workspace.project_rail_open, "the rail stays compact");
            })
            .unwrap();
        click(visual, "rail-workspace-changes");
        window
            .update(visual, |shell, _, cx| {
                assert_eq!(panel(shell, cx), Some(RightTab::Changes));
            })
            .unwrap();
        // Pressed again, the one that is showing closes the panel.
        click(visual, "rail-workspace-changes");
        window
            .update(visual, |shell, _, cx| assert_eq!(panel(shell, cx), None))
            .unwrap();
    }

    #[gpui::test]
    fn the_compact_rail_lists_sessions_as_a_tree_under_the_pointer(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, other, session) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        window
            .update(visual, |shell, w, cx| shell.open(session, w, cx))
            .unwrap();
        tree(window, visual, &[]);
        window
            .update(visual, |shell, _, cx| {
                shell.workspace.project_rail_open = false;
                shell.invalidate_chrome(cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        let button = visual.debug_bounds("rail-workspace-sessions").unwrap();
        let rest = |visual: &mut VisualTestContext, millis: u64| {
            visual
                .executor()
                .advance_clock(std::time::Duration::from_millis(millis));
            visual.run_until_parked();
        };
        let open = |visual: &mut VisualTestContext| {
            window
                .update(visual, |shell, _, _| {
                    shell.menu_open(&MenuTarget::RailSessions)
                })
                .unwrap()
        };
        // Crossing the button does not open the list; resting on it does,
        // and the rail stays as small as it was made.
        visual.simulate_mouse_move(button.center(), None, gpui::Modifiers::none());
        visual.run_until_parked();
        assert!(!open(visual));
        rest(visual, 250);
        assert!(open(visual));
        window
            .update(visual, |shell, _, _| {
                assert!(!shell.workspace.project_rail_open)
            })
            .unwrap();
        // Projects are listed closed, as in the tree; a click opens one
        // and its sessions are listed under it, in the tree too.
        let project = "/work/another-project";
        assert!(at(visual, format!("menu-action-rail-session:{other}")).is_none());
        let row = at(visual, format!("menu-action-rail-project:{project}")).unwrap();
        visual.simulate_mouse_move(row.center(), None, gpui::Modifiers::none());
        visual.simulate_click(row.center(), gpui::Modifiers::none());
        visual.run_until_parked();
        assert!(open(visual), "the list stays while projects are opened");
        window
            .update(visual, |shell, _, _| {
                assert!(shell.project_rail_expanded(project))
            })
            .unwrap();
        let row = at(visual, format!("menu-action-rail-session:{other}")).unwrap();
        // The pointer on the list keeps it open however long it stays.
        visual.simulate_mouse_move(row.center(), None, gpui::Modifiers::none());
        rest(visual, 1000);
        assert!(open(visual));
        // A session picked there comes in front and the list goes.
        visual.simulate_click(row.center(), gpui::Modifiers::none());
        visual.run_until_parked();
        assert!(!open(visual));
        window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.workspace.active, Some(other));
                assert!(!shell.workspace.project_rail_open);
            })
            .unwrap();
        // Opened again and left alone, it closes by itself.
        rest(visual, 500);
        let button = visual.debug_bounds("rail-workspace-sessions").unwrap();
        visual.simulate_mouse_move(
            gpui::point(px(900.), px(600.)),
            None,
            gpui::Modifiers::none(),
        );
        visual.run_until_parked();
        visual.simulate_mouse_move(button.center(), None, gpui::Modifiers::none());
        visual.run_until_parked();
        rest(visual, 250);
        assert!(open(visual));
        visual.simulate_mouse_move(
            gpui::point(px(900.), px(600.)),
            None,
            gpui::Modifiers::none(),
        );
        rest(visual, 200);
        assert!(open(visual), "a moment away is forgiven");
        rest(visual, 400);
        assert!(!open(visual));
        // A click opens it without the wait, and closes it again.
        visual.simulate_click(button.center(), gpui::Modifiers::none());
        visual.run_until_parked();
        assert!(open(visual));
        visual.simulate_click(button.center(), gpui::Modifiers::none());
        visual.run_until_parked();
        assert!(!open(visual));
    }

    fn at(visual: &mut VisualTestContext, id: String) -> Option<gpui::Bounds<Pixels>> {
        visual.debug_bounds(Box::leak(id.into_boxed_str()))
    }

    fn project_ix(
        window: WindowHandle<Shell>,
        visual: &mut VisualTestContext,
        path: &str,
    ) -> usize {
        window
            .update(visual, |shell, _, _| {
                shell
                    .workspace
                    .projects
                    .iter()
                    .position(|p| p == path)
                    .unwrap()
            })
            .unwrap()
    }

    #[gpui::test]
    fn an_expanded_project_lists_its_sessions_under_it_and_a_click_opens_one(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, a, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let other = "/work/another-project";
        tree(window, visual, &[]);
        assert!(
            at(visual, format!("rail-session-{a}")).is_none(),
            "a collapsed project lists nothing"
        );
        tree(window, visual, &[other]);
        let ix = project_ix(window, visual, other);
        let button = at(visual, format!("rail-project-button-{ix}")).unwrap();
        let row = at(visual, format!("rail-session-{a}")).unwrap();
        assert!(row.top() >= button.bottom(), "{row:?} under {button:?}");
        assert!(row.left() > button.left(), "children are indented");
        let loaded = window.update(visual, |s, _, _| s.sessions.len()).unwrap();
        visual.simulate_click(row.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.workspace.project, other);
                assert_eq!(shell.workspace.active, Some(a));
                assert!(shell.sessions.len() <= loaded);
            })
            .unwrap();
    }

    #[gpui::test]
    fn the_chevron_toggles_a_project(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, a, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let other = "/work/another-project";
        tree(window, visual, &[]);
        let ix = project_ix(window, visual, other);
        let chevron = at(visual, format!("rail-project-chevron-{ix}")).unwrap();
        visual.simulate_click(chevron.center(), Default::default());
        visual.run_until_parked();
        assert!(at(visual, format!("rail-session-{a}")).is_some());
        window
            .update(visual, |shell, _, _| {
                assert!(shell.workspace.project_rail_expanded.contains(other));
                assert_ne!(shell.workspace.project, other, "the chevron only toggles");
            })
            .unwrap();
        visual.simulate_click(chevron.center(), Default::default());
        visual.run_until_parked();
        assert!(at(visual, format!("rail-session-{a}")).is_none());
    }

    #[gpui::test]
    fn a_projects_terminals_are_listed_and_a_click_shows_that_dock(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::shell::bind_keys(cx);
            crate::terminal::bind(cx);
            cx.set_reduce_motion(true);
        });
        let (window, _, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let other = "/work/another-project";
        window
            .update(visual, |shell, _, _| {
                shell.workspace.docks.insert(
                    other.into(),
                    workspace::TerminalDock {
                        terminals: vec![other.into()],
                        ..Default::default()
                    },
                );
            })
            .unwrap();
        tree(window, visual, &[other]);
        let row = at(visual, format!("rail-terminal-{other}-0"))
            .expect("the dock's terminal is a row under its project");
        window
            .update(visual, |shell, _, _| {
                assert!(
                    !shell.terminals.contains_key(other),
                    "listing a terminal does not start its shell"
                );
            })
            .unwrap();
        visual.simulate_click(row.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.workspace.project, other);
                let dock = &shell.workspace.docks[other];
                assert!(dock.open && dock.active == 0);
                assert_eq!(shell.terminals[other].len(), 1);
            })
            .unwrap();
    }

    #[gpui::test]
    fn the_tree_never_loads_the_chats_of_projects_it_lists(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = window(cx);
        let count = window
            .update(cx, |shell, _, _| {
                for i in 0..1000 {
                    shell
                        .workspace
                        .add_project(&format!("/projects/project-{i}"));
                }
                shell.sessions.len()
            })
            .unwrap();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let all: Vec<String> = (0..1000)
            .map(|i| format!("/projects/project-{i}"))
            .collect();
        let refs: Vec<&str> = all.iter().map(String::as_str).collect();
        tree(window, visual, &refs);
        assert!(visual.debug_bounds("rail-project-999").is_none());
        window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.sessions.len(), count);
                // Only the open projects drawn on screen read their worktrees.
                let loads = shell.rail_worktrees.loads;
                assert!(loads > 0 && loads < 100, "{loads} worktree reads");
            })
            .unwrap();
    }

    #[gpui::test]
    fn dragging_an_expanded_project_takes_its_children_along(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, a, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let other = "/work/another-project";
        tree(window, visual, &[other]);
        let ix = project_ix(window, visual, other);
        let button = at(visual, format!("rail-project-button-{ix}")).unwrap();
        let child = at(visual, format!("rail-session-{a}")).unwrap();
        let down = button.center();
        visual.simulate_mouse_down(down, MouseButton::Left, Default::default());
        let to = down + gpui::point(px(0.), px(60.));
        visual.simulate_mouse_move(to, MouseButton::Left, Default::default());
        visual.run_until_parked();
        visual.simulate_mouse_move(
            to + gpui::point(px(0.), px(1.)),
            MouseButton::Left,
            Default::default(),
        );
        visual.run_until_parked();
        let moved_button = at(visual, format!("rail-project-button-{ix}")).unwrap();
        let moved_child = at(visual, format!("rail-session-{a}")).unwrap();
        assert_eq!(
            moved_child.top() - child.top(),
            moved_button.top() - button.top(),
            "the child row follows its project while it is dragged"
        );
        visual.simulate_mouse_up(to, MouseButton::Left, Default::default());
        visual.run_until_parked();
    }

    #[gpui::test]
    fn the_tree_replaces_the_workspace_column(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        tree(window, visual, &[]);
        assert!(
            visual.debug_bounds("sidebar-frame").is_none(),
            "sessions live in the tree, so the middle column is gone"
        );
        assert!(visual.debug_bounds("project-rail-frame").is_some());
    }

    #[gpui::test]
    fn the_session_filters_apply_to_the_tree_and_each_row_carries_its_provider(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, a, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let other = "/work/another-project";
        tree(window, visual, &[other]);
        let row = at(visual, format!("rail-session-{a}")).unwrap();
        assert!(row.size.height >= px(28.), "rows are tall enough to read");
        window
            .update(visual, |shell, _, cx| {
                shell.workspace.session_filters.status.working = true;
                shell.invalidate_chrome(cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        assert!(
            at(visual, format!("rail-session-{a}")).is_none(),
            "an idle session is filtered out by Working"
        );
        window
            .update(visual, |shell, _, cx| {
                shell.workspace.session_filters = Default::default();
                shell.invalidate_chrome(cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        assert!(at(visual, format!("rail-session-{a}")).is_some());
        assert!(
            visual.debug_bounds("sidebar-filter-button").is_some(),
            "the filter menu moves into the rail with the tree"
        );
    }

    #[gpui::test]
    fn a_session_row_renames_from_its_menu_and_a_double_click(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            crate::shell::bind_keys(cx);
            crate::input::bind(cx);
            crate::popover::bind(cx);
        });
        let (window, a, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let other = "/work/another-project";
        tree(window, visual, &[other]);
        let row = at(visual, format!("rail-session-{a}")).unwrap();
        visual.simulate_mouse_down(row.center(), MouseButton::Right, Default::default());
        visual.simulate_mouse_up(row.center(), MouseButton::Right, Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, w, cx| {
                assert!(shell.menu_open(&MenuTarget::Session(a)));
                shell.run_menu(MenuTarget::Session(a), "rename", None, w, cx);
                let renaming = shell.renaming.as_ref().unwrap();
                assert_eq!(renaming.host, session_groups::RenameHost::Rail);
                renaming
                    .input
                    .update(cx, |i, cx| i.set_text("Named in the rail".into(), cx));
            })
            .unwrap();
        visual.refresh().unwrap();
        assert!(
            at(visual, format!("session-rename-{a}")).is_some(),
            "the field takes the row's title"
        );
        visual.simulate_keystrokes("enter");
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                assert!(shell.renaming.is_none());
                assert_eq!(
                    shell.session_metadata(a, cx).display_title(),
                    "Named in the rail"
                );
            })
            .unwrap();
        // A double click on the row starts the same rename.
        visual.refresh().unwrap();
        let row = at(visual, format!("rail-session-{a}")).unwrap();
        for click_count in [1, 2] {
            visual.simulate_event(gpui::MouseDownEvent {
                button: MouseButton::Left,
                position: row.center(),
                modifiers: Default::default(),
                click_count,
                first_mouse: false,
            });
            visual.simulate_event(gpui::MouseUpEvent {
                button: MouseButton::Left,
                position: row.center(),
                modifiers: Default::default(),
                click_count,
            });
        }
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                let renaming = shell.renaming.as_ref().expect("a double click renames");
                assert_eq!(renaming.host, session_groups::RenameHost::Rail);
            })
            .unwrap();
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                assert!(shell.renaming.is_none());
                assert_eq!(
                    shell.session_metadata(a, cx).display_title(),
                    "Named in the rail"
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_session_row_archives_from_its_hover_button(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, a, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let other = "/work/another-project";
        tree(window, visual, &[other]);
        let row = at(visual, format!("rail-session-{a}")).unwrap();
        visual.simulate_mouse_move(row.center(), None, Default::default());
        visual.run_until_parked();
        let button = at(visual, format!("rail-archive-{a}")).unwrap();
        visual.simulate_click(button.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                assert!(shell.session_metadata(a, cx).summary.archived);
                assert_ne!(
                    shell.workspace.active,
                    Some(a),
                    "archiving does not also open the session"
                );
            })
            .unwrap();
        assert!(
            at(visual, format!("rail-session-{a}")).is_none(),
            "an archived session leaves the tree unless Archived is on"
        );
    }

    #[gpui::test]
    fn each_project_shows_its_apps_beside_its_name_and_each_icon_can_be_hidden(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let other = "/work/another-project";
        tree(window, visual, &[]);
        for path in [other, "/work/monocode"] {
            let ix = project_ix(window, visual, path);
            let row = at(visual, format!("rail-project-button-{ix}")).unwrap();
            for app in ["inbox", "notes", "database"] {
                let icon = at(visual, format!("rail-app-{app}-{ix}"))
                    .unwrap_or_else(|| panic!("{app} is offered for {path}"));
                assert!(
                    icon.top() >= row.top() && icon.bottom() <= row.bottom(),
                    "on the project's own row, collapsed or not"
                );
            }
        }
        let ix = project_ix(window, visual, other);
        window
            .update(visual, |shell, _, cx| {
                shell
                    .workspace
                    .preferences
                    .set_project_app_shown("inbox", false);
                shell.invalidate_chrome(cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        assert!(at(visual, format!("rail-app-inbox-{ix}")).is_none());
        assert!(at(visual, format!("rail-app-notes-{ix}")).is_some());
        window
            .update(visual, |shell, _, cx| {
                for app in &mut shell.workspace.preferences.sidebar_apps {
                    app.place = SidebarPlace::Menu;
                }
                shell.invalidate_chrome(cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        assert!(
            at(visual, format!("rail-app-notes-{ix}")).is_none(),
            "none left, none shown"
        );
    }

    #[gpui::test]
    fn a_hovered_projects_options_button_leaves_its_app_icons_clear(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        tree(window, visual, &[]);
        let ix = project_ix(window, visual, "/work/monocode");
        let row = at(visual, format!("rail-project-button-{ix}")).unwrap();
        visual.simulate_mouse_move(row.center(), None, Default::default());
        visual.run_until_parked();
        let options = at(visual, format!("rail-project-options-{ix}")).unwrap();
        let icons = at(visual, format!("rail-app-icons-{ix}")).unwrap();
        let shown = window
            .update(visual, |shell, _, _| {
                (PROJECT_APPS.iter().rev())
                    .find(|(app, _, _)| shell.workspace.preferences.project_app_shown(app))
                    .map(|(app, _, _)| *app)
            })
            .unwrap()
            .expect("an app icon is shown");
        let last = at(visual, format!("rail-app-{shown}-{ix}")).unwrap();
        assert!(
            last.right() <= options.left(),
            "the last app icon ends before the options button: {last:?} {options:?}"
        );
        assert!(icons.right() <= row.right());
    }

    #[gpui::test]
    fn the_minimum_project_rail_width_keeps_all_five_app_icons_clear_of_both_buttons(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let project = "/work/monocode";
        window
            .update(visual, |shell, _, _| {
                for (app, _, _) in PROJECT_APPS {
                    shell
                        .workspace
                        .preferences
                        .set_sidebar_place(app, SidebarPlace::Projects);
                }
            })
            .unwrap();
        tree(window, visual, &[]);
        let ix = project_ix(window, visual, project);
        let min = workspace::PROJECT_RAIL_MIN_WIDTH;
        window
            .update(visual, |shell, _, cx| {
                shell.workspace.project_rail_width = min;
                shell.invalidate_chrome(cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        let row = at(visual, format!("rail-project-button-{ix}")).unwrap();
        visual.simulate_mouse_move(row.center(), None, Default::default());
        visual.run_until_parked();
        let new_session = at(visual, format!("rail-project-new-session-{ix}")).unwrap();
        let options = at(visual, format!("rail-project-options-{ix}")).unwrap();
        let icons = at(visual, format!("rail-app-icons-{ix}")).unwrap();
        let last = at(visual, format!("rail-app-{}-{ix}", PROJECT_APPS[4].0)).unwrap();
        assert!(
            last.right() <= new_session.left(),
            "New session sits after the last app icon in the strip: {last:?} {new_session:?}"
        );
        assert!(
            new_session.left() >= icons.left() && new_session.right() <= icons.right(),
            "New session lives inside the app icon strip: {new_session:?} {icons:?}"
        );
        assert!(
            new_session.right() <= options.left(),
            "New session ends before the options button at min width {min}: {new_session:?} {options:?}"
        );
        assert!(
            options.right() <= row.right() && icons.right() <= row.right(),
            "both the strip and the options button stay within the row: {icons:?} {options:?} {row:?}"
        );

        // Even when every app icon is moved off the project row, the strip
        // stays visible with the New session button alone.
        window
            .update(visual, |shell, _, cx| {
                for app in &mut shell.workspace.preferences.sidebar_apps {
                    app.place = SidebarPlace::Menu;
                }
                shell.invalidate_chrome(cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        for (app, _, _) in PROJECT_APPS {
            assert!(at(visual, format!("rail-app-{app}-{ix}")).is_none());
        }
        let new_session = at(visual, format!("rail-project-new-session-{ix}"))
            .expect("New session remains when no app icons are shown");
        let options = at(visual, format!("rail-project-options-{ix}")).unwrap();
        assert!(new_session.right() <= options.left());
    }

    #[gpui::test]
    fn a_sleeping_project_without_app_icons_keeps_its_asleep_mark_left_of_new_session(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let other = "/work/another-project";
        window
            .update(visual, |shell, _, _| {
                for app in &mut shell.workspace.preferences.sidebar_apps {
                    app.place = SidebarPlace::Menu;
                }
                shell.workspace.slept_projects.insert(other.into(), 1);
            })
            .unwrap();
        tree(window, visual, &[]);
        let ix = project_ix(window, visual, other);
        let moon = at(visual, format!("rail-project-asleep-{ix}"))
            .expect("a sleeping project without app icons keeps its asleep mark");
        let new_session = at(visual, format!("rail-project-new-session-{ix}"))
            .expect("the New session button stays visible beside the asleep mark");
        let options = at(visual, format!("rail-project-options-{ix}")).unwrap();
        assert!(
            moon.right() <= new_session.left(),
            "the asleep mark sits left of the New session button: {moon:?} {new_session:?}"
        );
        assert!(new_session.right() <= options.left());
    }

    #[gpui::test]
    fn a_project_row_new_session_button_stays_clear_of_icons_and_starts_in_main_checkout(
        cx: &mut TestAppContext,
    ) {
        use super::super::worktree_dialog::tests::repo;
        use socode_core::worktree::{self, CreateRequest};
        use std::path::Path;

        cx.update(|cx| {
            crate::shell::bind_keys(cx);
            crate::terminal::bind(cx);
            cx.set_reduce_motion(true);
        });
        let (_temp, main, root) = repo();
        let (window, in_worktree, direct) = window(cx);
        let store = window
            .update(cx, |shell, _, _| shell.store.clone())
            .unwrap();
        worktree::meta::save_prefs(
            &locked(&store).unwrap(),
            &worktree::Prefs {
                root: Some(root),
                ..Default::default()
            },
        )
        .unwrap();
        let managed = worktree::create::create(
            &CreateRequest::new(Path::new(&main), "managed-one"),
            &store,
            &|_| {},
        )
        .unwrap()
        .path
        .to_string_lossy()
        .into_owned();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let other = "/work/another-project";
        let chats = "/work/chats";
        window
            .update(visual, |shell, _, cx| {
                shell.workspace.chats = Some(chats.into());
                shell.workspace.add_project(chats);
                shell.workspace.add_project(&main);
                for (id, copy) in [(in_worktree, Some(managed.clone())), (direct, None)] {
                    let summary = shell.session_summaries.get_mut(&id).unwrap();
                    summary.cwd = main.clone();
                    summary.has_messages = true;
                    shell.session_worktrees.insert(id, copy.clone());
                    if let Some(view) = shell.sessions.get(&id) {
                        view.update(cx, |v, _| {
                            v.summary.cwd = main.clone();
                            v.summary.has_messages = true;
                            v.settings.worktree_cwd = copy.clone();
                        });
                    }
                }
            })
            .unwrap();
        tree(window, visual, &[main.as_str()]);

        // The project lists both a session and a worktree; on hover its New
        // session button is shown beside the options button and leaves the app
        // icons clear.
        assert!(at(visual, format!("rail-session-{direct}")).is_some());
        assert!(at(visual, format!("rail-worktree-{managed}")).is_some());
        let ix = project_ix(window, visual, &main);
        let row = at(visual, format!("rail-project-button-{ix}")).unwrap();
        visual.simulate_mouse_move(row.center(), None, Default::default());
        visual.run_until_parked();
        let new_session = at(visual, format!("rail-project-new-session-{ix}"))
            .expect("the project row shows a New session button");
        let options = at(visual, format!("rail-project-options-{ix}")).unwrap();
        let icons = at(visual, format!("rail-app-icons-{ix}")).unwrap();
        let shown = window
            .update(visual, |shell, _, _| {
                (PROJECT_APPS.iter().rev())
                    .find(|(app, _, _)| shell.workspace.preferences.project_app_shown(app))
                    .map(|(app, _, _)| *app)
            })
            .unwrap()
            .expect("an app icon is shown");
        let last = at(visual, format!("rail-app-{shown}-{ix}")).unwrap();
        assert!(
            last.right() <= new_session.left(),
            "the last app icon ends before the New session button: {last:?} {new_session:?}"
        );
        assert!(
            new_session.right() <= options.left(),
            "the New session button sits beside the options button: {new_session:?} {options:?}"
        );
        assert!(icons.right() <= row.right());

        // The Chats row has an options button but no New session button.
        let chats_ix = project_ix(window, visual, chats);
        assert!(at(visual, format!("rail-project-options-{chats_ix}")).is_some());
        assert!(at(visual, format!("rail-project-new-session-{chats_ix}")).is_none());

        // With a worktree focused (active worktree session), clicking the `+`
        // opens the ProjectNew menu with exactly New Session, New Terminal,
        // New Browser in that order and creates no session by itself.
        window
            .update(visual, |shell, w, cx| {
                shell.terminals_in_dock = true;
                shell.select_rail_worktree(main.clone(), managed.clone(), w, cx);
                assert_eq!(shell.worktree_focus[&main].path, managed);
                assert_eq!(shell.workspace.active, Some(in_worktree));
            })
            .unwrap();
        visual.run_until_parked();
        let before = window
            .update(visual, |shell, _, _| shell.session_summaries.len())
            .unwrap();
        let plus = at(visual, format!("rail-project-new-session-{ix}")).unwrap();
        visual.simulate_click(plus.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, w, cx| {
                assert!(shell.menu_open(&MenuTarget::ProjectNew { path: main.clone() }));
                assert_eq!(
                    shell.session_summaries.len(),
                    before,
                    "clicking + opens the menu and creates no session by itself"
                );
                let mut events = Vec::new();
                let (_, items, _, _) = shell.menu_items(
                    &MenuTarget::ProjectNew { path: main.clone() },
                    &mut events,
                    w,
                    cx,
                );
                assert_eq!(items.len(), 3);
                assert!(matches!(
                    &items[0],
                    MenuItem::Action(a) if a.id.as_ref() == "new-session" && a.label.as_ref() == "New Session"
                ));
                assert!(matches!(
                    &items[1],
                    MenuItem::Action(a) if a.id.as_ref() == "new-terminal" && a.label.as_ref() == "New Terminal"
                ));
                assert!(matches!(
                    &items[2],
                    MenuItem::Action(a) if a.id.as_ref() == "new-browser" && a.label.as_ref() == "New Browser"
                ));
            })
            .unwrap();

        // Choosing New Terminal opens a terminal in the project folder without
        // disturbing worktree focus or the active session.
        let new_terminal = visual.debug_bounds("menu-action-new-terminal").unwrap();
        visual.simulate_click(new_terminal.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, w, cx| {
                let dock = &shell.workspace.docks[&main];
                assert!(dock.open);
                assert_eq!(dock.terminals, vec![main.clone()]);
                assert_eq!(shell.terminals[&main][0].read(cx).cwd, main);
                assert_eq!(shell.dock_focused(w, cx), Some(0));
                assert_eq!(shell.workspace.active, Some(in_worktree));
                assert_eq!(shell.worktree_focus[&main].path, managed);
            })
            .unwrap();

        // Choosing New Session creates one session in the project folder and
        // clears worktree focus without collapsing the row or starting a drag.
        let before = window
            .update(visual, |shell, _, _| shell.session_summaries.len())
            .unwrap();
        let plus = at(visual, format!("rail-project-new-session-{ix}")).unwrap();
        visual.simulate_click(plus.center(), Default::default());
        visual.run_until_parked();
        let new_session = visual.debug_bounds("menu-action-new-session").unwrap();
        visual.simulate_click(new_session.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.session_summaries.len(), before + 1);
                let id = shell.workspace.active.expect("a new session is active");
                assert_ne!(id, in_worktree);
                assert_ne!(id, direct);
                assert_eq!(shell.session_working_copy(id, cx), main);
                assert_eq!(shell.sessions[&id].read(cx).settings.worktree_cwd, None);
                assert!(!shell.worktree_focus.contains_key(&main));
                assert!(shell.workspace.project_rail_expanded.contains(&main));
                assert!(shell.project_rail_drag.is_none());
            })
            .unwrap();

        // Even when a focused worktree has no open tab (empty workspace
        // showing), choosing New Session from the project row's `+` still
        // clears worktree focus and starts the session in the main checkout
        // (where `new_chat` alone would stay in the empty worktree).
        window
            .update(visual, |shell, w, cx| {
                shell.select_worktree(
                    Some(crate::worktree_switcher::WorktreeFocus {
                        path: format!("{managed}-empty"),
                        branch: Some("empty".into()),
                    }),
                    w,
                    cx,
                );
                assert!(shell.empty_workspace_showing(cx));
                assert!(shell.worktree_focus.contains_key(&main));
            })
            .unwrap();
        visual.run_until_parked();
        let before = window
            .update(visual, |shell, _, _| shell.session_summaries.len())
            .unwrap();
        let plus = at(visual, format!("rail-project-new-session-{ix}")).unwrap();
        visual.simulate_click(plus.center(), Default::default());
        visual.run_until_parked();
        let new_session = visual.debug_bounds("menu-action-new-session").unwrap();
        visual.simulate_click(new_session.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.session_summaries.len(), before + 1);
                let id = shell.workspace.active.expect("a new session is active");
                assert_eq!(shell.session_working_copy(id, cx), main);
                assert_eq!(shell.sessions[&id].read(cx).settings.worktree_cwd, None);
                assert!(!shell.worktree_focus.contains_key(&main));
            })
            .unwrap();

        // Choosing New Browser on a project that is not the current one selects
        // it and opens a browser pane there without toggling its tree row.
        let other_ix = project_ix(window, visual, other);
        let other_btn = at(visual, format!("rail-project-new-session-{other_ix}")).unwrap();
        visual.simulate_click(other_btn.center(), Default::default());
        visual.run_until_parked();
        let new_browser = visual.debug_bounds("menu-action-new-browser").unwrap();
        visual.simulate_click(new_browser.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.workspace.project, other);
                let pane = shell.workspace.active.expect("browser pane is active");
                let browser = shell
                    .workspace
                    .browser_panes
                    .get(&pane)
                    .expect("a browser pane opened");
                assert_eq!(shell.session_summaries[&browser.owner].cwd, other);
                assert!(!shell.workspace.project_rail_expanded.contains(other));
            })
            .unwrap();

        // Choosing New Session on a non-current project selects it and creates
        // one session in its main checkout.
        let before = window
            .update(visual, |shell, _, _| shell.session_summaries.len())
            .unwrap();
        let main_btn = at(visual, format!("rail-project-new-session-{ix}")).unwrap();
        visual.simulate_click(main_btn.center(), Default::default());
        visual.run_until_parked();
        let new_session = visual.debug_bounds("menu-action-new-session").unwrap();
        visual.simulate_click(new_session.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.workspace.project, main);
                assert_eq!(shell.session_summaries.len(), before + 1);
                let id = shell.workspace.active.expect("a new session is active");
                assert_eq!(shell.session_working_copy(id, cx), main);
                assert_eq!(shell.sessions[&id].read(cx).settings.worktree_cwd, None);
            })
            .unwrap();
    }

    #[gpui::test]
    fn double_click_and_empty_project_new_session_row_still_work(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let empty = "/work/empty-project";
        let monocode = "/work/monocode";
        window
            .update(visual, |shell, _, _| {
                shell.workspace.add_project(empty);
            })
            .unwrap();
        tree(window, visual, &[empty]);

        // An empty project's "New session" row still creates a session there.
        let empty_ix = project_ix(window, visual, empty);
        let before = window
            .update(visual, |shell, _, _| shell.session_summaries.len())
            .unwrap();
        let row = at(visual, format!("rail-new-session-{empty_ix}"))
            .expect("empty project lists a New session row");
        visual.simulate_click(row.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.workspace.project, empty);
                assert_eq!(shell.session_summaries.len(), before + 1);
                let id = shell.workspace.active.unwrap();
                assert_eq!(shell.session_working_copy(id, cx), empty);
            })
            .unwrap();

        // Double clicking a project row still creates a new session there.
        let ix = project_ix(window, visual, monocode);
        let button = at(visual, format!("rail-project-button-{ix}")).unwrap();
        let target = gpui::point(button.left() + px(40.), button.center().y);
        let before = window
            .update(visual, |shell, _, _| shell.session_summaries.len())
            .unwrap();
        for click_count in [1, 2] {
            visual.simulate_event(gpui::MouseDownEvent {
                button: MouseButton::Left,
                position: target,
                modifiers: Default::default(),
                click_count,
                first_mouse: false,
            });
            visual.simulate_event(gpui::MouseUpEvent {
                button: MouseButton::Left,
                position: target,
                modifiers: Default::default(),
                click_count,
            });
        }
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.workspace.project, monocode);
                assert_eq!(shell.session_summaries.len(), before + 1);
                let id = shell.workspace.active.unwrap();
                assert_eq!(shell.session_working_copy(id, cx), monocode);
            })
            .unwrap();
    }

    struct HiddenOnRowHover {
        left: Pixels,
        painted: std::rc::Rc<std::cell::Cell<usize>>,
    }

    impl Render for HiddenOnRowHover {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let painted = self.painted.clone();
            div().relative().size_full().child(
                div()
                    .id("row")
                    .absolute()
                    .left(self.left)
                    .top_0()
                    .size(px(50.))
                    .group("row")
                    .child(
                        div()
                            .id("stats")
                            .flex()
                            .group_hover("row", |s| s.hidden())
                            .child(div().size(px(10.)).child(gpui::canvas(
                                |_, _, _| {},
                                move |_, _, _, _| painted.set(painted.get() + 1),
                            ))),
                    ),
            )
        }
    }

    // The diff stats hide on row hover. Prepaint takes group hover from what
    // the last mouse move left, paint from the live hit test, so a row moving
    // out from under a still mouse hid the stats for prepaint (skipping their
    // children) and showed them for paint, which panicked.
    #[gpui::test]
    fn hidden_on_row_hover_survives_the_row_moving_under_a_still_mouse(cx: &mut TestAppContext) {
        let painted = std::rc::Rc::new(std::cell::Cell::new(0));
        let window = cx.add_window({
            let painted = painted.clone();
            move |_, _| HiddenOnRowHover {
                left: px(0.),
                painted,
            }
        });
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        visual.simulate_mouse_move(gpui::point(px(25.), px(25.)), None, Default::default());
        visual.run_until_parked();
        let hovered = painted.get();
        window
            .update(visual, |view, _, cx| {
                view.left = px(200.);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        visual.simulate_mouse_move(gpui::point(px(30.), px(30.)), None, Default::default());
        visual.run_until_parked();
        assert!(painted.get() > hovered, "shown again once the row is gone");
    }

    #[gpui::test]
    fn an_app_icon_switches_to_its_project_and_opens_the_app(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let db = tempfile::tempdir().unwrap();
        let other = "/work/another-project";
        window
            .update(visual, |shell, _, _| {
                shell.database_dir = db.path().to_owned()
            })
            .unwrap();
        tree(window, visual, &[other]);
        let ix = project_ix(window, visual, other);
        for (app, view) in [
            ("notes", AppView::Notes),
            ("database", AppView::Database),
            ("api", AppView::Api),
        ] {
            // Away first, so the last icon's tooltip is not in the way.
            visual.simulate_mouse_move(gpui::point(px(800.), px(500.)), None, Default::default());
            visual.run_until_parked();
            let icon = at(visual, format!("rail-app-{app}-{ix}")).unwrap();
            visual.simulate_click(icon.center(), Default::default());
            visual.run_until_parked();
            window
                .update(visual, |shell, _, _| {
                    assert_eq!(shell.workspace.project, other);
                    assert_eq!(shell.active_app_view(), Some(view));
                })
                .unwrap();
        }
    }

    fn click_app(
        window: WindowHandle<Shell>,
        visual: &mut VisualTestContext,
        app: &str,
        project: &str,
    ) {
        let ix = project_ix(window, visual, project);
        visual.simulate_mouse_move(gpui::point(px(800.), px(500.)), None, Default::default());
        visual.run_until_parked();
        let icon = at(visual, format!("rail-app-{app}-{ix}")).unwrap();
        visual.simulate_click(icon.center(), Default::default());
        visual.run_until_parked();
    }

    /// The app view tab `project`'s scope holds, if any.
    fn app(shell: &Shell, view: AppView, project: &str) -> Option<i64> {
        shell.scope_view_pane(&TitleTab::App(view), &shell.scope_key(project))
    }

    #[gpui::test]
    fn app_tabs_belong_to_their_project_and_come_back_with_it(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let db = tempfile::tempdir().unwrap();
        let (other, here) = ("/work/another-project", "/work/monocode");
        window
            .update(visual, |shell, _, _| {
                shell.database_dir = db.path().to_owned()
            })
            .unwrap();
        tree(window, visual, &[]);
        click_app(window, visual, "notes", other);
        window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.workspace.project, other);
                let notes = app(shell, AppView::Notes, other).unwrap();
                assert_eq!(shell.workspace.active, Some(notes));
                assert!(!shell.classic_surface_open(cx));
            })
            .unwrap();
        visual.refresh().unwrap();
        visual.run_until_parked();

        // Another project's groups have their own app tabs, not this one's.
        click_app(window, visual, "database", here);
        window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.workspace.project, here);
                assert_eq!(shell.active_app_view(), Some(AppView::Database));
                assert!(app(shell, AppView::Database, here).is_some());
                assert!(app(shell, AppView::Notes, here).is_none());
            })
            .unwrap();
        visual.refresh().unwrap();
        visual.run_until_parked();

        // Going back to the project lands on the app tab it had open.
        window
            .update(visual, |shell, window, cx| {
                shell.select_project(other.into(), window, cx)
            })
            .unwrap();
        visual.run_until_parked();
        window
            .update(visual, |shell, window, cx| {
                assert_eq!(shell.active_app_view(), Some(AppView::Notes));
                // Closing the tab leaves the view; the group's chat takes over.
                shell.close_app_view(window, cx);
                assert_eq!(shell.active_app_view(), None);
                assert!(shell.workspace.active.is_some());
                assert!(app(shell, AppView::Notes, other).is_none());
                assert!(app(shell, AppView::Database, here).is_some());
            })
            .unwrap();
    }

    #[gpui::test]
    fn removing_a_project_drops_its_app_tabs(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let db = tempfile::tempdir().unwrap();
        let other = "/work/another-project";
        window
            .update(visual, |shell, _, _| {
                shell.database_dir = db.path().to_owned()
            })
            .unwrap();
        tree(window, visual, &[]);
        click_app(window, visual, "notes", other);
        window
            .update(visual, |shell, window, cx| {
                let notes = app(shell, AppView::Notes, other).unwrap();
                shell.workspace.set_pinned(notes, true);
                shell.archive_project(other, window, cx);
                assert!(app(shell, AppView::Notes, other).is_none());
                assert!(!shell.workspace.view_panes.contains_key(&notes));
                assert!(shell.workspace.tab_of(notes).is_none());
            })
            .unwrap();
    }

    #[gpui::test]
    fn the_tree_drops_the_rail_rows_of_apps_its_projects_carry(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let rows = |visual: &mut VisualTestContext| {
            visual.refresh().unwrap();
            visual.run_until_parked();
            ["Inbox", "Notes", "Database"]
                .map(|label| at(visual, format!("sidebar-navigation-{label}")).is_some())
        };
        tree(window, visual, &[]);
        assert_eq!(rows(visual), [false, false, false]);
        // An app hidden from the project rows keeps its rail row.
        window
            .update(visual, |shell, _, cx| {
                let prefs = &mut shell.workspace.preferences;
                for app in ["inbox", "database", "api", "redis"] {
                    prefs.set_sidebar_place(app, SidebarPlace::Top);
                }
                shell.invalidate_chrome(cx);
            })
            .unwrap();
        assert_eq!(rows(visual), [true, false, true]);
    }

    #[gpui::test]
    fn each_project_is_a_card_set_apart_from_the_next(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, _) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let other = "/work/another-project";
        tree(window, visual, &[other]);
        let order = window
            .update(visual, |shell, _, _| shell.workspace.projects.clone())
            .unwrap();
        let ix = project_ix(window, visual, other);
        // The open project's card runs from its row to its last child.
        let top = at(visual, format!("rail-card-top-{ix}")).expect("the card's head");
        let rows = at(visual, format!("rail-card-row-{ix}")).expect("the card's rows");
        assert_eq!(rows.left(), top.left());
        assert_eq!(rows.right(), top.right());
        let button = at(visual, format!("rail-project-button-{ix}")).unwrap();
        assert!(top.left() < button.left() && button.right() < top.right());
        // The next project's card starts a gap below it.
        if let Some(next) = order.get(ix + 1) {
            let next_ix = project_ix(window, visual, next);
            let next = at(visual, format!("rail-card-top-{next_ix}")).unwrap();
            assert!(next.top() >= rows.bottom() + px(CARD_GAP) - px(0.5));
        } else {
            let previous = at(visual, format!("rail-card-top-{}", ix - 1)).unwrap();
            assert!(top.top() >= previous.bottom() + px(CARD_GAP) - px(0.5));
        }
    }

    #[gpui::test]
    fn the_project_menu_starts_sessions_and_terminals_in_the_main_checkout(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            crate::shell::bind_keys(cx);
            crate::terminal::bind(cx);
            cx.set_reduce_motion(true);
        });
        let (window, _, active) = window(cx);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let project = "/work/monocode";
        let other = "/work/another-project";
        let worktree = "/work/monocode-worktrees/feature";
        let chats = "/work/chats";
        window
            .update(visual, |shell, w, cx| {
                shell.workspace.chats = Some(chats.into());
                shell.workspace.add_project(chats);
                shell.open(active, w, cx);
                shell.sessions[&active].update(cx, |session, _| {
                    session.settings.worktree_cwd = Some(worktree.into());
                });
                shell
                    .session_worktrees
                    .insert(active, Some(worktree.into()));
                shell.worktree_focus.insert(
                    project.into(),
                    crate::worktree_switcher::WorktreeFocus {
                        path: worktree.into(),
                        branch: Some("feature".into()),
                    },
                );
                shell.terminals_in_dock = true;
            })
            .unwrap();
        tree(window, visual, &[project]);

        // Chats' menu does not offer main-checkout session or terminal items.
        window
            .update(visual, |shell, w, cx| {
                shell.open_menu(
                    MenuTarget::Project {
                        path: chats.into(),
                        rail: true,
                    },
                    Anchor::Point(gpui::point(px(300.), px(60.))),
                    w,
                    cx,
                );
            })
            .unwrap();
        visual.run_until_parked();
        assert!(visual.debug_bounds("menu-action-new-session").is_none());
        assert!(visual.debug_bounds("menu-action-new-terminal").is_none());
        assert!(visual.debug_bounds("menu-action-new-browser").is_none());
        window
            .update(visual, |shell, _, cx| shell.close_menu(cx))
            .unwrap();
        visual.run_until_parked();

        // Real project menu lists "New session", "New terminal", and
        // "New browser" first, followed by a separator.
        let ix = project_ix(window, visual, project);
        let options = at(visual, format!("rail-project-options-{ix}")).unwrap();
        visual.simulate_click(options.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, w, cx| {
                let mut events = Vec::new();
                let (_, items, _, _) = shell.menu_items(
                    &MenuTarget::Project {
                        path: project.into(),
                        rail: true,
                    },
                    &mut events,
                    w,
                    cx,
                );
                assert!(matches!(
                    &items[0],
                    MenuItem::Action(a) if a.id.as_ref() == "new-session" && a.label.as_ref() == "New session"
                ));
                assert!(matches!(
                    &items[1],
                    MenuItem::Action(a) if a.id.as_ref() == "new-terminal" && a.label.as_ref() == "New terminal"
                ));
                assert!(matches!(
                    &items[2],
                    MenuItem::Action(a) if a.id.as_ref() == "new-browser" && a.label.as_ref() == "New browser"
                ));
                assert!(matches!(&items[3], MenuItem::Separator));
            })
            .unwrap();

        // "New terminal" opens a dock terminal in the project folder without
        // disturbing worktree focus or the active session.
        let new_terminal = visual.debug_bounds("menu-action-new-terminal").unwrap();
        visual.simulate_click(new_terminal.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, w, cx| {
                let dock = &shell.workspace.docks[project];
                assert!(dock.open);
                assert_eq!(dock.terminals, vec![project.to_owned()]);
                assert_eq!(shell.terminals[project][0].read(cx).cwd, project);
                assert_eq!(shell.dock_focused(w, cx), Some(0));
                assert_eq!(shell.workspace.active, Some(active));
                assert_eq!(shell.worktree_focus[project].path, worktree);
            })
            .unwrap();

        // "New session" opens one session in the project's main checkout and
        // clears worktree focus.
        let before = window
            .update(visual, |shell, _, _| shell.session_summaries.len())
            .unwrap();
        let options = at(visual, format!("rail-project-options-{ix}")).unwrap();
        visual.simulate_click(options.center(), Default::default());
        visual.run_until_parked();
        let new_session = visual.debug_bounds("menu-action-new-session").unwrap();
        visual.simulate_click(new_session.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.session_summaries.len(), before + 1);
                let id = shell.workspace.active.expect("new session is active");
                assert_ne!(id, active);
                assert_eq!(shell.session_working_copy(id, cx), project);
                assert_eq!(shell.sessions[&id].read(cx).settings.worktree_cwd, None);
                assert!(!shell.worktree_focus.contains_key(project));
            })
            .unwrap();

        // "New terminal" on a non-current project selects it and opens a
        // terminal in its folder.
        let other_ix = project_ix(window, visual, other);
        let other_options = at(visual, format!("rail-project-options-{other_ix}")).unwrap();
        visual.simulate_click(other_options.center(), Default::default());
        visual.run_until_parked();
        let new_terminal = visual.debug_bounds("menu-action-new-terminal").unwrap();
        visual.simulate_click(new_terminal.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, w, cx| {
                assert_eq!(shell.workspace.project, other);
                let dock = &shell.workspace.docks[other];
                assert!(dock.open);
                assert_eq!(dock.terminals, vec![other.to_owned()]);
                assert_eq!(shell.terminals[other][0].read(cx).cwd, other);
                assert_eq!(shell.dock_focused(w, cx), Some(0));
            })
            .unwrap();

        // "New browser" from the project menu selects the project and opens a
        // browser pane there.
        let options = at(visual, format!("rail-project-options-{ix}")).unwrap();
        visual.simulate_click(options.center(), Default::default());
        visual.run_until_parked();
        let new_browser = visual.debug_bounds("menu-action-new-browser").unwrap();
        visual.simulate_click(new_browser.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.workspace.project, project);
                let pane = shell.workspace.active.expect("browser pane is active");
                let browser = shell
                    .workspace
                    .browser_panes
                    .get(&pane)
                    .expect("a browser pane opened");
                assert_eq!(shell.session_summaries[&browser.owner].cwd, project);
            })
            .unwrap();
    }
}
