//! The rail tree's worktree rows (spec §7.3): under an open local Git project, its
//! managed and legacy worktrees (and external ones when the repository shows them),
//! each expandable to the sessions working there, plus creations in progress.
//!
//! The list comes from `git worktree list` joined with the stored metadata. It is
//! read in the background, only for a project whose row is drawn and open, and kept
//! per project until a create, a delete or a Settings change marks it stale.
use super::project_rail::{ProjectRailRow, RailTerminal};
use super::*;
use crate::worktree_switcher::WorktreeFocus;
use socode_core::{
    files::{is_equal_or_inside, path_key},
    worktree::{self, Ownership},
};
use std::path::Path;

/// Sessions listed under an open worktree.
const MAX_WORKTREE_SESSIONS: usize = 8;

/// One worktree row's data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RailWorktree {
    pub path: String,
    pub branch: Option<String>,
    /// The meta's display name when the user chose one, else the branch, else the
    /// folder name.
    pub name: String,
    pub ownership: Ownership,
}

/// What one load found for a project.
#[derive(Clone, Debug, Default)]
pub(super) struct Listed {
    /// The main checkout, as Git spells it.
    pub main: Option<String>,
    pub trees: Vec<RailWorktree>,
}

/// The per-project cache.
#[derive(Default)]
pub(super) struct RailWorktrees {
    lists: HashMap<String, Listed>,
    /// Projects whose list is shown but must be read again.
    stale: HashSet<String>,
    loading: HashMap<String, gpui::Task<()>>,
    /// Loads started, for tests.
    #[cfg(test)]
    pub loads: usize,
    /// Times the lists were marked stale, for tests.
    #[cfg(test)]
    pub invalidations: usize,
}

/// The worktrees the rail lists for `project`: never the main checkout or a missing
/// directory; external ones only when the repository's prefs show them.
pub(super) fn load(project: &Path, store: &Database) -> Result<Listed, String> {
    let entries = worktree::catalog::list_in(project, store)?;
    let main = entries
        .iter()
        .find(|e| e.ownership == Ownership::Main)
        .map(|e| e.path.clone());
    let show_external = match &main {
        Some(main) => {
            worktree::meta::repo_prefs(&*locked(store)?, main)
                .unwrap_or_default()
                .show_external
        }
        None => false,
    };
    let trees = entries
        .into_iter()
        .filter(|e| !e.missing)
        .filter(|e| match e.ownership {
            Ownership::Main => false,
            Ownership::Managed | Ownership::Legacy => true,
            Ownership::External => show_external,
        })
        .map(|e| {
            let path = e.path.to_string_lossy().into_owned();
            let folder = project_name(&path).to_string();
            // Only the dialog's and switcher's display names are the user's; a
            // session-made worktree's is a slug of the prompt (as is a name that
            // only repeats the folder). Its branch, renamed once the session's
            // checkout is named, reads better.
            let name = e
                .meta
                .as_ref()
                .filter(|m| {
                    matches!(
                        m.created_by,
                        worktree::CreatedBy::Dialog | worktree::CreatedBy::Switcher
                    )
                })
                .map(|m| m.display_name.trim().to_owned())
                .filter(|n| !n.is_empty() && *n != folder)
                .or_else(|| e.branch.clone())
                .unwrap_or(folder);
            RailWorktree {
                path,
                branch: e.branch,
                name,
                ownership: e.ownership,
            }
        })
        .collect();
    Ok(Listed {
        main: main.map(|m| m.to_string_lossy().into_owned()),
        trees,
    })
}

/// Marks a project's final child row, which carries the gap before the next project.
pub(super) fn mark_last(row: &mut ProjectRailRow) {
    match row {
        ProjectRailRow::Session { last, .. }
        | ProjectRailRow::Terminal { last, .. }
        | ProjectRailRow::More { last, .. }
        | ProjectRailRow::Worktree { last, .. }
        | ProjectRailRow::WorktreeSession { last, .. }
        | ProjectRailRow::Folder { last, .. }
        | ProjectRailRow::PendingWorktree { last, .. }
        | ProjectRailRow::NewSession { last, .. }
        | ProjectRailRow::Subagent { last, .. } => *last = true,
        _ => {}
    }
}

/// Index in `trees` of the listed worktree containing `copy`, or `None` when
/// `copy` is `project`'s root or not inside any listed worktree.
fn rail_worktree_index(project: &str, copy: &str, trees: &[RailWorktree]) -> Option<usize> {
    if trees.is_empty() || path_key(copy) == path_key(project) {
        return None;
    }
    trees.iter().position(|t| is_equal_or_inside(copy, &t.path))
}

/// A short, stable number for a worktree's element ids.
pub(super) fn ordinal(path: &str) -> usize {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path_key(path).hash(&mut hasher);
    hasher.finish() as usize
}

impl Shell {
    /// Read `project`'s worktrees in the background unless they are known and fresh
    /// or already being read.
    pub(super) fn ensure_rail_worktrees(&mut self, project: &str, cx: &mut Context<Self>) {
        let cache = &self.rail_worktrees;
        if cache.loading.contains_key(project)
            || (cache.lists.contains_key(project) && !cache.stale.contains(project))
        {
            return;
        }
        #[cfg(test)]
        {
            self.rail_worktrees.loads += 1;
        }
        let store = self.store.clone();
        let folder = project.to_owned();
        let work = cx
            .background_executor()
            .spawn(async move { load(Path::new(&folder), &store) });
        let key = project.to_owned();
        let task = cx.spawn(async move |this, cx| {
            let listed = work.await;
            let _ = this.update(cx, |this, cx| {
                this.rail_worktrees.loading.remove(&key);
                this.rail_worktrees.stale.remove(&key);
                // A folder that is not a repository simply lists nothing.
                let listed = listed.unwrap_or_default();
                let changed = this
                    .rail_worktrees
                    .lists
                    .get(&key)
                    .is_none_or(|old| old.trees != listed.trees || old.main != listed.main);
                this.rail_worktrees.lists.insert(key, listed);
                if changed {
                    this.projects_frame.update(cx, |_, cx| cx.notify());
                }
            });
        });
        self.rail_worktrees.loading.insert(project.to_owned(), task);
    }

    /// Worktrees changed somewhere (created, deleted, reconciled, Settings): every
    /// cached list is read again the next time its project is drawn open. The old
    /// rows stay until then, so nothing flickers.
    pub(super) fn invalidate_rail_worktrees(&mut self, cx: &mut Context<Self>) {
        let cache = &mut self.rail_worktrees;
        #[cfg(test)]
        {
            cache.invalidations += 1;
        }
        // A read already running may predate the change.
        cache.loading.clear();
        cache.stale.extend(cache.lists.keys().cloned());
        self.projects_frame.update(cx, |_, cx| cx.notify());
        // The Worktrees tab lists the same, with each one's state.
        if let Some(panel) = &self.right_panel {
            let pane = panel.read(cx).worktrees.clone();
            pane.update(cx, |pane, cx| pane.reload(cx));
        }
    }

    /// A worktree was made or removed outside the dialogs (an app or Mono API call):
    /// the rail, Settings and the Git state read again.
    pub(crate) fn worktrees_changed_elsewhere(&mut self, cx: &mut Context<Self>) {
        self.invalidate_rail_worktrees(cx);
        self.refresh_settings_worktrees(cx);
        self.sync_git(cx);
    }

    fn rail_worktree(&self, project: &str, path: &str) -> Option<&RailWorktree> {
        let key = path_key(path);
        self.rail_worktrees
            .lists
            .get(project)?
            .trees
            .iter()
            .find(|t| path_key(&t.path) == key)
    }

    /// Whether `path` is `project`'s main checkout, which the rail never deletes.
    fn rail_worktree_is_main(&self, project: &str, path: &str) -> bool {
        let key = path_key(path);
        key == path_key(project)
            || self
                .rail_worktrees
                .lists
                .get(project)
                .and_then(|l| l.main.as_deref())
                .is_some_and(|main| path_key(main) == key)
            || self
                .rail_worktree(project, path)
                .is_some_and(|t| t.ownership == Ownership::Main)
    }

    /// The listed worktree `id` sits under in `project`'s rail tree, or `None`
    /// when it is a direct child of the project.
    fn session_rail_worktree(&self, project: &str, id: i64, cx: &App) -> Option<&RailWorktree> {
        let trees = self
            .rail_worktrees
            .lists
            .get(project)
            .map_or(&[][..], |l| l.trees.as_slice());
        let copy = self.session_working_copy(id, cx);
        rail_worktree_index(project, copy, trees).map(|ix| &trees[ix])
    }

    /// Select the checkout `session` is listed under in the rail tree before
    /// opening it; a no-op when that checkout is already selected.
    pub(super) fn select_rail_session_worktree(&mut self, session: i64, cx: &App) {
        if !self.session_summaries.contains_key(&session) || self.deleting.contains(&session) {
            return;
        }
        let project = self.session_metadata(session, cx).summary.cwd.clone();
        let target = self
            .session_rail_worktree(&project, session, cx)
            .map(|tree| WorktreeFocus {
                path: tree.path.clone(),
                branch: tree.branch.clone(),
            });
        let already = match (self.worktree_focus.get(&project), &target) {
            (Some(current), Some(target)) => path_key(&current.path) == path_key(&target.path),
            (None, None) => true,
            _ => false,
        };
        if already {
            return;
        }
        self.set_worktree_focus(&project, target);
    }

    /// The rows for `project`'s worktrees, with the sessions and terminals of
    /// each open one, then its pending creations. Sessions and terminals
    /// working in a listed worktree leave `ids` and `terminals`.
    pub(super) fn project_rail_worktree_rows(
        &self,
        project: &str,
        ids: &mut Vec<i64>,
        terminals: &mut Vec<(RailTerminal, &str)>,
        cx: &App,
    ) -> Vec<ProjectRailRow> {
        let trees = self
            .rail_worktrees
            .lists
            .get(project)
            .map_or(&[][..], |l| l.trees.as_slice());
        let mut under: Vec<Vec<i64>> = vec![Vec::new(); trees.len()];
        let mut under_terminals: Vec<Vec<RailTerminal>> = vec![Vec::new(); trees.len()];
        if !trees.is_empty() {
            ids.retain(|id| {
                let copy = self.session_working_copy(*id, cx);
                // A session whose worktree is gone stays with the project.
                match rail_worktree_index(project, copy, trees) {
                    Some(ix) => {
                        under[ix].push(*id);
                        false
                    }
                    None => true,
                }
            });
            terminals.retain(|(source, cwd)| {
                // A terminal whose worktree is gone or archived stays with the project.
                match rail_worktree_index(project, cwd, trees) {
                    Some(ix) if !self.worktree_archived(&trees[ix].path) => {
                        under_terminals[ix].push(source.clone());
                        false
                    }
                    _ => true,
                }
            });
        }
        let mut rows = Vec::new();
        for ((tree, sessions), tree_terminals) in trees.iter().zip(under).zip(under_terminals) {
            if self.worktree_archived(&tree.path) {
                continue;
            }
            rows.push(ProjectRailRow::Worktree {
                project: project.to_owned(),
                path: tree.path.clone(),
                sessions: sessions.len(),
                last: false,
            });
            if self.rail_worktree_open(&tree.path) {
                let mut sessions = sessions;
                let (hidden, extra) =
                    self.rail_listed(&mut sessions, &tree.path, MAX_WORKTREE_SESSIONS, cx);
                rows.extend(
                    sessions
                        .into_iter()
                        .map(|id| ProjectRailRow::WorktreeSession {
                            project: project.to_owned(),
                            id,
                            last: false,
                        }),
                );
                if hidden > 0 || extra > 0 {
                    rows.push(ProjectRailRow::More {
                        project: project.to_owned(),
                        hidden,
                        extra,
                        worktree: Some(tree.path.clone()),
                        last: false,
                    });
                }
                rows.extend(
                    tree_terminals
                        .into_iter()
                        .map(|source| ProjectRailRow::Terminal {
                            project: project.to_owned(),
                            source,
                            nested: true,
                            last: false,
                        }),
                );
            }
        }
        rows.extend(self.pending_worktrees_for(project).into_iter().map(|p| {
            ProjectRailRow::PendingWorktree {
                project: project.to_owned(),
                id: p.id,
                last: false,
            }
        }));
        rows
    }

    fn worktree_archived(&self, path: &str) -> bool {
        let key = path_key(path);
        (self.workspace.archived_worktrees.iter()).any(|w| path_key(&w.path) == key)
    }

    /// The session works in an archived worktree, so no list shows it.
    pub(super) fn in_archived_worktree(&self, id: i64, cx: &App) -> bool {
        let archived = &self.workspace.archived_worktrees;
        !archived.is_empty() && {
            let copy = self.session_working_copy(id, cx);
            archived.iter().any(|w| is_equal_or_inside(copy, &w.path))
        }
    }

    /// Closes the worktree's tabs and drops it, with its chats, from the rail.
    /// The folder stays; opening a chat there or selecting it brings it back.
    pub(super) fn archive_worktree(
        &mut self,
        project: String,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rail_worktree_is_main(&project, &path) || self.worktree_archived(&path) {
            return;
        }
        let name = self
            .rail_worktree(&project, &path)
            .map_or_else(|| project_name(&path).to_string(), |t| t.name.clone());
        let focused = (self.worktree_focus.get(&project))
            .is_some_and(|focus| path_key(&focus.path) == path_key(&path));
        if focused && self.workspace.project == project {
            self.select_worktree(None, window, cx);
        } else if focused {
            self.worktree_focus.remove(&project);
        }
        let panes: Vec<i64> = (self.workspace.open_sessions().into_iter())
            .filter(|pane| {
                self.session_summaries
                    .contains_key(&self.workspace.session_for_pane(*pane))
                    && is_equal_or_inside(self.session_working_copy(*pane, cx), &path)
            })
            .collect();
        for pane in panes {
            self.close_pane(pane, window, cx);
        }
        self.workspace.archived_worktrees.insert(
            0,
            crate::workspace::ArchivedWorktree {
                project,
                path,
                name,
            },
        );
        self.persist(cx);
        self.invalidate_chrome(cx);
        self.projects_frame.update(cx, |_, cx| cx.notify());
    }

    /// Brings back the archived worktree `path` is, or is inside.
    pub(super) fn unarchive_worktree(&mut self, path: &str, cx: &mut Context<Self>) {
        let archived = &mut self.workspace.archived_worktrees;
        let before = archived.len();
        archived.retain(|w| !is_equal_or_inside(path, &w.path));
        if archived.len() != before {
            self.persist(cx);
            self.invalidate_chrome(cx);
            self.projects_frame.update(cx, |_, cx| cx.notify());
        }
    }

    /// The worktree's row is open (the default) in the rail's tree.
    pub(super) fn rail_worktree_open(&self, path: &str) -> bool {
        !self
            .workspace
            .project_rail_worktrees_collapsed
            .contains(path)
    }

    pub(super) fn toggle_rail_worktree_expanded(&mut self, path: &str, cx: &mut Context<Self>) {
        let closed = &mut self.workspace.project_rail_worktrees_collapsed;
        if !closed.remove(path) {
            closed.insert(path.into());
        }
        self.persist(cx);
        self.projects_frame.update(cx, |_, cx| cx.notify());
    }

    /// Make `path` the focus of `project`, switching to the project first.
    pub(super) fn select_rail_worktree(
        &mut self,
        project: String,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.project != project {
            self.select_project(project.clone(), window, cx);
        }
        if self.workspace.project != project {
            return;
        }
        let branch = self
            .rail_worktree(&project, &path)
            .and_then(|t| t.branch.clone());
        self.select_worktree(Some(WorktreeFocus { path, branch }), window, cx);
        self.invalidate_chrome(cx);
        self.projects_frame.update(cx, |_, cx| cx.notify());
    }

    /// "New session here": a new chat of `project` working in `path`.
    fn new_session_in_rail_worktree(
        &mut self,
        project: String,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_rail_worktree(project.clone(), path.clone(), window, cx);
        if self.workspace.project != project {
            return;
        }
        // Selecting may already have brought up a blank chat there, or (on a
        // first launch) started creating one in `pending_project_blanks`.
        let blank_here = match self.workspace.active {
            None => self
                .pending_project_blanks
                .contains(&Self::pending_blank_key(&project, Some(&path))),
            Some(id) => {
                let id = self.workspace.session_for_pane(id);
                self.session_summaries.contains_key(&id)
                    && !self.session_metadata(id, cx).summary.has_messages
                    && path_key(self.session_working_copy(id, cx)) == path_key(&path)
            }
        };
        if !blank_here {
            self.new_chat_in_selected_checkout(cx);
        }
    }

    /// The worktree row's context menu.
    pub(super) fn rail_worktree_menu(
        &self,
        project: &str,
        path: &str,
    ) -> (SharedString, Vec<MenuItem>, f32, MenuStyle) {
        let name = self
            .rail_worktree(project, path)
            .map(|t| t.name.clone())
            .unwrap_or_else(|| project_name(path).to_string());
        let mut items: Vec<MenuItem> = vec![
            MenuAction::new("worktree-open", "Open")
                .icon("folder-tree")
                .into(),
            MenuAction::new("worktree-new-session", "New session here")
                .icon("plus")
                .into(),
            MenuItem::Separator,
            MenuAction::new("worktree-copy-path", "Copy path")
                .icon("copy")
                .into(),
            MenuAction::new("reveal", REVEAL_LABEL)
                .icon("folder-open")
                .into(),
        ];
        if !self.rail_worktree_is_main(project, path) {
            items.extend([
                MenuItem::Separator,
                MenuAction::new("worktree-archive", "Archive")
                    .icon("archive")
                    .into(),
                MenuAction::new("worktree-delete", "Delete…")
                    .icon("trash")
                    .danger()
                    .into(),
            ]);
        }
        (
            format!("Worktree actions for {name}").into(),
            items,
            220.,
            MenuStyle::Group,
        )
    }

    pub(super) fn run_rail_worktree_menu(
        &mut self,
        project: String,
        path: String,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            "worktree-open" => self.select_rail_worktree(project, path, window, cx),
            "worktree-new-session" => self.new_session_in_rail_worktree(project, path, window, cx),
            "worktree-copy-path" => cx.write_to_clipboard(ClipboardItem::new_string(path)),
            "reveal" => cx.reveal_path(Path::new(&path)),
            "worktree-archive" => self.archive_worktree(project, path, window, cx),
            "worktree-delete" if !self.rail_worktree_is_main(&project, &path) => {
                self.open_delete_worktree_dialog(project, path, window, cx)
            }
            _ => {}
        }
    }

    pub(super) fn project_rail_worktree_row(
        &mut self,
        project: String,
        path: String,
        sessions: usize,
        last: bool,
        plate: Option<super::project_rail_tree::WorktreePlate>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tree) = self.rail_worktree(&project, &path).cloned() else {
            return div().into_any_element();
        };
        let n = ordinal(&path);
        let expanded = self.rail_worktree_open(&path);
        let focused = self.worktree_selected_in_rail(&project, &path);
        let branch = tree.branch.clone().filter(|b| *b != tree.name);
        let selector = format!("rail-worktree-{path}");
        let chevron_selector = format!("rail-worktree-chevron-{path}");
        let (toggle_path, click_path, menu_path) = (path.clone(), path.clone(), path.clone());
        let (click_project, menu_project) = (project.clone(), project.clone());
        let label = match &branch {
            Some(branch) => format!("Worktree, {} on {branch}", tree.name),
            None => format!("Worktree, {}", tree.name),
        };
        let archive_selector = format!("rail-worktree-archive-{path}");
        let (archive_project, archive_path) = (project.clone(), path.clone());
        let archive = div()
            .id(("rail-worktree-archive", n))
            .debug_selector(move || archive_selector.clone())
            .role(Role::Button)
            .aria_label(format!("Archive {}", tree.name))
            .tooltip(crate::theme::tip("Archive worktree"))
            .group("rail-worktree-archive")
            .absolute()
            .right_0()
            .top(px(-3.))
            .size(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .invisible()
            .group_hover("rail-worktree-hover", |s| s.visible())
            .hover(|s| s.bg(content(0.12)))
            .child(
                icon("archive", 13.)
                    .group_hover("rail-worktree-archive", |s| s.text_color(content(1.))),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.archive_worktree(archive_project.clone(), archive_path.clone(), window, cx);
            }));
        self.project_rail_child_frame(("rail-worktree-row", n).into(), &project, last, plate, cx)
            .child(
                self.project_rail_child_button(&project, ("rail-worktree", n), label, focused)
                    .group("rail-worktree-hover")
                    .debug_selector(move || selector.clone())
                    .aria_expanded(expanded)
                    .gap(px(6.))
                    .child(
                        div()
                            .id(("rail-worktree-chevron", n))
                            .debug_selector(move || chevron_selector.clone())
                            .role(Role::Button)
                            .aria_label(if expanded {
                                "Collapse worktree"
                            } else {
                                "Expand worktree"
                            })
                            .aria_expanded(expanded)
                            .size(px(14.))
                            .ml(px(-4.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .hover(|s| s.bg(content(0.1)))
                            .child(
                                icon(
                                    if expanded {
                                        "chevron-down"
                                    } else {
                                        "chevron-right"
                                    },
                                    11.,
                                )
                                .text_color(content(0.5)),
                            )
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle_rail_worktree_expanded(&toggle_path, cx);
                            })),
                    )
                    .child(
                        icon("git-branch", 13.)
                            .flex_shrink_0()
                            .text_color(content(if focused { 0.9 } else { 0.5 })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex_shrink(1.)
                                    .min_w_0()
                                    .truncate()
                                    .child(SharedString::from(tree.name.clone())),
                            )
                            .when_some(branch, |d, branch| {
                                d.child(
                                    div()
                                        .flex_shrink(1.)
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(11.))
                                        .text_color(content(0.4))
                                        .child(SharedString::from(branch)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_shrink_0()
                            .h(px(14.))
                            .min_w(px(20.))
                            .flex()
                            .items_center()
                            .justify_end()
                            .when(sessions > 0, |d| {
                                d.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(content(0.4))
                                        .group_hover("rail-worktree-hover", |s| s.invisible())
                                        .child(sessions.to_string()),
                                )
                            })
                            .child(archive),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let path = click_path.clone();
                        if !this.rail_worktree_open(&path) {
                            this.toggle_rail_worktree_expanded(&path, cx);
                        }
                        this.select_rail_worktree(click_project.clone(), path, window, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                            this.open_menu(
                                MenuTarget::RailWorktree {
                                    project: menu_project.clone(),
                                    path: menu_path.clone(),
                                },
                                Anchor::Point(e.position),
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn project_rail_pending_worktree_row(
        &mut self,
        project: String,
        id: u64,
        last: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(pending) = self.pending_worktrees.iter().find(|p| p.id == id) else {
            return div().into_any_element();
        };
        let failed = pending.error.is_some();
        let status = pending.status();
        let name = pending.display_name.clone();
        let small = |id: (&'static str, usize), selector: String, label: &'static str| {
            div()
                .id(id)
                .debug_selector(move || selector.clone())
                .role(Role::Button)
                .aria_label(label)
                .flex_shrink_0()
                .px(px(5.))
                .rounded_sm()
                .text_size(px(11.))
                .text_color(content(0.7))
                .cursor_pointer()
                .hover(|s| s.bg(content(0.12)).text_color(content(1.)))
                .child(label)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        let n = id as usize;
        let mark = if failed {
            icon("alert-circle", 13.)
                .text_color(rgb(0xf87171))
                .into_any_element()
        } else {
            crate::right_panel::spinner(("rail-pending-spinner", n), "loader", 12.)
        };
        self.project_rail_child_frame(("rail-pending-row", n).into(), &project, last, None, cx)
            .child(
                self.project_rail_child_button(
                    &project,
                    ("rail-pending", n),
                    format!("Creating {name}, {status}"),
                    false,
                )
                .debug_selector(move || format!("rail-pending-worktree-{id}"))
                .cursor_default()
                .gap(px(6.))
                .child(
                    div()
                        .size(px(14.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(mark),
                )
                .child(
                    div()
                        .flex_shrink(1.)
                        .min_w_0()
                        .truncate()
                        .child(SharedString::from(name)),
                )
                .child(
                    div()
                        .debug_selector(move || format!("rail-pending-status-{id}"))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.))
                        .text_color(if failed {
                            rgb(0xf87171).into()
                        } else {
                            content(0.45)
                        })
                        .child(SharedString::from(status)),
                )
                .when(failed, |d| {
                    d.child(
                        small(
                            ("rail-pending-retry", n),
                            format!("rail-pending-retry-{id}"),
                            "Retry",
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.retry_worktree_create(id, window, cx)
                            },
                        )),
                    )
                    .child(
                        small(
                            ("rail-pending-dismiss", n),
                            format!("rail-pending-dismiss-{id}"),
                            "Dismiss",
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.dismiss_pending_worktree(id, cx)
                        })),
                    )
                }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::super::worktree_create::{PendingWorktree, WorktreeOrigin};
    use super::super::worktree_dialog::tests::{git, repo};
    use super::*;
    use crate::shell::tests::window;
    use gpui::{TestAppContext, VisualTestContext, WindowHandle, size};
    use socode_core::worktree::{CreateRequest, Phase};
    use std::path::PathBuf;

    struct Fixture {
        _temp: tempfile::TempDir,
        main: String,
        managed: String,
        legacy: String,
        external: String,
        window: WindowHandle<Shell>,
        /// In `main`, working in `managed`.
        in_worktree: i64,
        /// In `main` itself.
        direct: i64,
    }

    fn at(visual: &mut VisualTestContext, id: String) -> Option<gpui::Bounds<Pixels>> {
        visual.debug_bounds(Box::leak(id.into_boxed_str()))
    }

    /// A repository with a managed, a legacy and an external worktree, added to the
    /// test shell with the rail tree on; `main` is not expanded yet.
    fn fixture(cx: &mut TestAppContext) -> (Fixture, VisualTestContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (temp, main, root) = repo();
        let base = PathBuf::from(&main).parent().unwrap().to_path_buf();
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
        let created = worktree::create::create(
            &CreateRequest::new(Path::new(&main), "managed-one"),
            &store,
            &|_| {},
        )
        .unwrap();
        let managed = created.path.to_string_lossy().into_owned();
        let legacy = base.join("project-worktrees/legacy-one");
        let external = base.join("elsewhere/ext-one");
        for (branch, path) in [("legacy-one", &legacy), ("ext-one", &external)] {
            git(
                Path::new(&main),
                &[
                    "worktree",
                    "add",
                    "-q",
                    "-b",
                    branch,
                    &path.to_string_lossy(),
                ],
            );
        }
        let visual = VisualTestContext::from_window(window.into(), cx);
        let mut fixture = Fixture {
            _temp: temp,
            main,
            managed,
            legacy: legacy.to_string_lossy().into_owned(),
            external: external.to_string_lossy().into_owned(),
            window,
            in_worktree,
            direct,
        };
        let mut visual = visual;
        visual.simulate_resize(size(px(1500.), px(900.)));
        let f = &mut fixture;
        window
            .update(&mut visual, |shell, _, cx| {
                shell.workspace.add_project(&f.main);
                for (id, copy) in [(f.in_worktree, Some(f.managed.clone())), (f.direct, None)] {
                    let summary = shell.session_summaries.get_mut(&id).unwrap();
                    summary.cwd = f.main.clone();
                    summary.has_messages = true;
                    shell.session_worktrees.insert(id, copy.clone());
                    if let Some(view) = shell.sessions.get(&id) {
                        view.update(cx, |v, _| {
                            v.summary.cwd = f.main.clone();
                            v.summary.has_messages = true;
                            v.settings.worktree_cwd = copy.clone();
                        });
                    }
                }
                shell.workspace.classic_layout = true;
                shell.workspace.project_rail_open = true;
                shell.workspace.preferences.monos = false;
                shell.workspace.project_rail_expanded.clear();
                shell.invalidate_chrome(cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        (fixture, visual)
    }

    fn expand(f: &Fixture, visual: &mut VisualTestContext, worktrees: &[&str]) {
        f.window
            .update(visual, |shell, _, cx| {
                shell.workspace.project_rail_expanded.insert(f.main.clone());
                // Only `worktrees` open; every other row closed.
                shell.workspace.project_rail_worktrees_collapsed =
                    [&f.managed, &f.legacy, &f.external]
                        .into_iter()
                        .filter(|p| !worktrees.contains(&p.as_str()))
                        .cloned()
                        .collect();
                shell.invalidate_chrome(cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
    }

    fn loads(f: &Fixture, visual: &mut VisualTestContext) -> usize {
        f.window
            .update(visual, |shell, _, _| shell.rail_worktrees.loads)
            .unwrap()
    }

    #[gpui::test]
    fn an_open_project_lists_managed_and_legacy_worktrees_and_external_ones_on_request(
        cx: &mut TestAppContext,
    ) {
        let (f, mut visual) = fixture(cx);
        let visual = &mut visual;
        assert_eq!(loads(&f, visual), 0, "a closed project reads no worktrees");
        assert!(at(visual, format!("rail-worktree-{}", f.managed)).is_none());
        expand(&f, visual, &[]);
        assert_eq!(loads(&f, visual), 1);
        let project = f
            .window
            .update(visual, |s, _, _| {
                s.workspace
                    .projects
                    .iter()
                    .position(|p| *p == f.main)
                    .unwrap()
            })
            .unwrap();
        let button = at(visual, format!("rail-project-button-{project}")).unwrap();
        let managed = at(visual, format!("rail-worktree-{}", f.managed))
            .expect("a managed worktree is a row under its project");
        assert!(managed.top() >= button.bottom());
        assert!(at(visual, format!("rail-worktree-{}", f.legacy)).is_some());
        assert!(
            at(visual, format!("rail-worktree-{}", f.external)).is_none(),
            "other worktrees stay hidden"
        );
        assert!(at(visual, format!("rail-worktree-{}", f.main)).is_none());
        // Drawing again reads nothing more.
        f.window
            .update(visual, |shell, _, cx| {
                shell.projects_frame.update(cx, |_, cx| cx.notify())
            })
            .unwrap();
        visual.run_until_parked();
        assert_eq!(loads(&f, visual), 1);

        // "Show other worktrees" in Settings lists them after a reload.
        f.window
            .update(visual, |shell, _, cx| {
                let db = locked(&shell.store).unwrap();
                let mut prefs = worktree::meta::repo_prefs(&db, Path::new(&f.main)).unwrap();
                prefs.show_external = true;
                worktree::meta::save_repo_prefs(&db, Path::new(&f.main), &prefs).unwrap();
                drop(db);
                shell.invalidate_rail_worktrees(cx);
            })
            .unwrap();
        visual.run_until_parked();
        assert_eq!(loads(&f, visual), 2);
        assert!(at(visual, format!("rail-worktree-{}", f.external)).is_some());
        assert!(at(visual, format!("rail-worktree-{}", f.managed)).is_some());
    }

    #[gpui::test]
    fn a_worktree_row_starts_open_until_the_user_closes_it(cx: &mut TestAppContext) {
        let (f, mut visual) = fixture(cx);
        let visual = &mut visual;
        // Only the project is opened; no worktree was ever toggled.
        f.window
            .update(visual, |shell, _, cx| {
                shell.workspace.project_rail_expanded.insert(f.main.clone());
                shell.invalidate_chrome(cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        let nested = |visual: &mut VisualTestContext| {
            f.window
                .update(visual, |shell, _, _| {
                    shell.project_rail_list.rows.iter().any(|r| {
                        matches!(r, ProjectRailRow::WorktreeSession { id, .. } if *id == f.in_worktree)
                    })
                })
                .unwrap()
        };
        assert!(nested(visual), "its chats show straight away");
        f.window
            .update(visual, |shell, _, cx| {
                shell.toggle_rail_worktree_expanded(&f.managed, cx);
                shell.invalidate_chrome(cx);
            })
            .unwrap();
        visual.run_until_parked();
        assert!(!nested(visual), "closed by the user");
        f.window
            .update(visual, |shell, _, _| {
                assert!(
                    shell
                        .workspace
                        .project_rail_worktrees_collapsed
                        .contains(&f.managed),
                    "and remembered"
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn an_open_worktree_with_many_sessions_ends_in_a_more_row(cx: &mut TestAppContext) {
        let (f, mut visual) = fixture(cx);
        let visual = &mut visual;
        // Ten more sessions in the managed worktree: eleven with the fixture's.
        f.window
            .update(visual, |shell, _, cx| {
                for _ in 0..10 {
                    let mut summary = locked(&shell.store)
                        .unwrap()
                        .create("codex", &f.main)
                        .unwrap();
                    summary.has_messages = true;
                    let id = summary.id;
                    shell.add(summary, cx);
                    shell.session_summaries.get_mut(&id).unwrap().has_messages = true;
                    shell.session_worktrees.insert(id, Some(f.managed.clone()));
                    if let Some(view) = shell.sessions.get(&id) {
                        view.update(cx, |v, _| {
                            v.summary.has_messages = true;
                            v.settings.worktree_cwd = Some(f.managed.clone());
                        });
                    }
                }
            })
            .unwrap();
        expand(&f, visual, &[f.managed.as_str()]);
        let rows = f
            .window
            .update(visual, |shell, _, _| shell.project_rail_list.rows.clone())
            .unwrap();
        assert!(rows.iter().any(|r| matches!(r,
            ProjectRailRow::Worktree { path, sessions: 11, .. } if *path == f.managed)));
        let nested = rows
            .iter()
            .filter(|r| matches!(r, ProjectRailRow::WorktreeSession { .. }))
            .count();
        assert_eq!(nested, MAX_WORKTREE_SESSIONS);
        assert!(rows.iter().any(|r| matches!(r,
            ProjectRailRow::More { hidden: 3, worktree: Some(path), .. } if *path == f.managed)));
        // The project's own count is unaffected: its one direct session, nothing hidden.
        assert!(
            !rows
                .iter()
                .any(|r| matches!(r, ProjectRailRow::More { worktree: None, .. }))
        );
        let nested = |f: &Fixture, visual: &mut VisualTestContext| {
            f.window
                .update(visual, |shell, _, _| {
                    (shell.project_rail_list.rows.iter())
                        .filter(|r| matches!(r, ProjectRailRow::WorktreeSession { .. }))
                        .count()
                })
                .unwrap()
        };
        // A click lists the rest in place, and "Show less" takes them back.
        let more =
            at(visual, format!("rail-worktree-more-{}", f.managed)).expect("the more row is drawn");
        visual.simulate_click(more.center(), Default::default());
        visual.run_until_parked();
        assert_eq!(nested(&f, visual), 11);
        assert!(at(visual, format!("rail-worktree-more-{}", f.managed)).is_none());
        let less =
            at(visual, format!("rail-worktree-less-{}", f.managed)).expect("show less is drawn");
        visual.simulate_click(less.center(), Default::default());
        visual.run_until_parked();
        assert_eq!(nested(&f, visual), MAX_WORKTREE_SESSIONS);
        // The session in front of the user keeps its row past the limit; a
        // tab left open behind it does not.
        let oldest = f
            .window
            .update(visual, |shell, w, cx| {
                let listed: Vec<i64> = (shell.project_rail_list.rows.iter())
                    .filter_map(|r| match r {
                        ProjectRailRow::WorktreeSession { id, .. } => Some(*id),
                        _ => None,
                    })
                    .collect();
                let oldest = (shell.session_summaries.values())
                    .filter(|s| s.cwd == f.main && !listed.contains(&s.id))
                    .filter(|s| {
                        shell.session_worktrees.get(&s.id) == Some(&Some(f.managed.clone()))
                    })
                    .map(|s| s.id)
                    .min()
                    .unwrap();
                shell.open(oldest, w, cx);
                oldest
            })
            .unwrap();
        visual.run_until_parked();
        let rows = f
            .window
            .update(visual, |shell, _, _| shell.project_rail_list.rows.clone())
            .unwrap();
        assert!(
            rows.iter()
                .any(|r| matches!(r, ProjectRailRow::WorktreeSession { id, .. } if *id == oldest))
        );
        assert!(rows.iter().any(|r| matches!(r,
            ProjectRailRow::More { hidden: 2, worktree: Some(path), .. } if *path == f.managed)));
        f.window
            .update(visual, |shell, w, cx| {
                assert!(shell.workspace.tab_of(oldest).is_some());
                shell.open(f.direct, w, cx);
            })
            .unwrap();
        visual.run_until_parked();
        assert_eq!(nested(&f, visual), MAX_WORKTREE_SESSIONS);
    }

    #[gpui::test]
    fn the_list_is_read_again_after_changes_made_outside_the_dialogs(cx: &mut TestAppContext) {
        let (f, mut visual) = fixture(cx);
        let visual = &mut visual;
        expand(&f, visual, &[]);
        assert_eq!(loads(&f, visual), 1);

        // A session moved to another worktree (e.g. the composer created one).
        f.window
            .update(visual, |shell, _, cx| {
                let view = shell.sessions[&f.direct].clone();
                view.update(cx, |v, cx| {
                    v.settings.worktree_cwd = Some(f.legacy.clone());
                    cx.emit(crate::conversation::SessionChanged);
                });
            })
            .unwrap();
        visual.run_until_parked();
        assert_eq!(
            loads(&f, visual),
            2,
            "a session's new worktree reloads the list"
        );
        // The same worktree again changes nothing.
        f.window
            .update(visual, |shell, _, cx| {
                let view = shell.sessions[&f.direct].clone();
                view.update(cx, |_, cx| cx.emit(crate::conversation::SessionChanged));
            })
            .unwrap();
        visual.run_until_parked();
        assert_eq!(loads(&f, visual), 2);

        // Coming back to the window: worktrees may have changed outside the app.
        // (Called directly: a really active test window would start watching Git.)
        f.window
            .update(visual, |shell, _, cx| {
                shell.window_activation_changed(false, cx);
                shell.window_activation_changed(true, cx);
                shell.window_active = false;
            })
            .unwrap();
        visual.run_until_parked();
        assert_eq!(loads(&f, visual), 3, "activation reloads the list");

        // A creation dismissed while it ran still shows up.
        f.window
            .update(visual, |shell, w, cx| {
                let id = shell.start_worktree_create(
                    f.main.clone(),
                    CreateRequest::new(Path::new(&f.main), "dismissed-early"),
                    Default::default(),
                    WorktreeOrigin::Switcher,
                    w,
                    cx,
                );
                shell.dismiss_pending_worktree(id, cx);
            })
            .unwrap();
        visual.run_until_parked();
        let made = f
            .window
            .update(visual, |shell, _, _| {
                shell
                    .rail_worktrees
                    .lists
                    .get(&f.main)
                    .is_some_and(|l| l.trees.iter().any(|t| t.name == "dismissed-early"))
            })
            .unwrap();
        assert!(made, "the dismissed creation's worktree is listed");
        assert_eq!(loads(&f, visual), 4);
    }

    #[gpui::test]
    fn a_worktrees_sessions_are_listed_under_it_and_not_under_the_project(cx: &mut TestAppContext) {
        let (f, mut visual) = fixture(cx);
        let visual = &mut visual;
        expand(&f, visual, &[]);
        let rows = |visual: &mut VisualTestContext| {
            f.window
                .update(visual, |shell, _, _| shell.project_rail_list.rows.clone())
                .unwrap()
        };
        let listed = rows(visual);
        assert!(listed.iter().any(|r| matches!(r,
            ProjectRailRow::Worktree { path, sessions: 1, .. } if *path == f.managed)));
        assert!(
            !listed.iter().any(|r| matches!(r,
                ProjectRailRow::Session { id, .. } | ProjectRailRow::WorktreeSession { id, .. }
                    if *id == f.in_worktree)),
            "a closed worktree hides its sessions, and the project does not repeat them"
        );
        assert!(listed.iter().any(|r| matches!(r,
            ProjectRailRow::Session { id, .. } if *id == f.direct)));

        expand(&f, visual, &[f.managed.as_str()]);
        let listed = rows(visual);
        let ix = |pred: &dyn Fn(&ProjectRailRow) -> bool| listed.iter().position(pred);
        let tree =
            ix(&|r| matches!(r, ProjectRailRow::Worktree { path, .. } if *path == f.managed))
                .unwrap();
        let nested = ix(&|r| {
            matches!(r,
            ProjectRailRow::WorktreeSession { id, .. } if *id == f.in_worktree)
        })
        .expect("an open worktree lists its sessions");
        assert_eq!(nested, tree + 1);
        assert!(
            ix(&|r| matches!(r, ProjectRailRow::Session { id, .. } if *id == f.in_worktree))
                .is_none()
        );
        let row = at(visual, format!("rail-session-{}", f.in_worktree)).unwrap();
        let own = at(visual, format!("rail-session-{}", f.direct)).unwrap();
        let worktree = at(visual, format!("rail-worktree-{}", f.managed)).unwrap();
        assert!(row.top() >= worktree.bottom());
        assert!(
            row.left() > own.left(),
            "a worktree's sessions sit further in"
        );

        // Once its worktree is removed, a session is the project's again.
        f.window
            .update(visual, |shell, _, cx| {
                shell
                    .rail_worktrees
                    .lists
                    .get_mut(&f.main)
                    .unwrap()
                    .trees
                    .clear();
                shell.projects_frame.update(cx, |_, cx| cx.notify());
            })
            .unwrap();
        visual.run_until_parked();
        assert!(rows(visual).iter().any(|r| matches!(r,
            ProjectRailRow::Session { id, .. } if *id == f.in_worktree)));
    }

    #[gpui::test]
    fn clicking_a_worktree_switches_to_its_project_and_focuses_it(cx: &mut TestAppContext) {
        let (f, mut visual) = fixture(cx);
        let visual = &mut visual;
        f.window
            .update(visual, |shell, w, cx| {
                shell.select_project("/work/another-project".into(), w, cx)
            })
            .unwrap();
        expand(&f, visual, &[]);
        let row = at(visual, format!("rail-worktree-{}", f.legacy)).unwrap();
        visual.simulate_click(row.center(), Default::default());
        visual.run_until_parked();
        f.window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.workspace.project, f.main);
                let focus = &shell.worktree_focus[&f.main];
                assert_eq!(focus.path, f.legacy);
                assert_eq!(focus.branch.as_deref(), Some("legacy-one"));
                assert_eq!(shell.working_copy(), f.legacy);
            })
            .unwrap();

        // "New session here" starts a chat working in that worktree.
        let before = f
            .window
            .update(visual, |shell, _, _| shell.session_summaries.len())
            .unwrap();
        f.window
            .update(visual, |shell, w, cx| {
                shell.run_rail_worktree_menu(
                    f.main.clone(),
                    f.managed.clone(),
                    "worktree-new-session",
                    w,
                    cx,
                )
            })
            .unwrap();
        visual.run_until_parked();
        f.window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.worktree_focus[&f.main].path, f.managed);
                let id = shell.workspace.active.expect("a chat is in front");
                assert!(shell.session_summaries.len() > before);
                assert_ne!(id, f.in_worktree);
                assert_eq!(shell.session_working_copy(id, cx), f.managed);
            })
            .unwrap();
    }

    #[gpui::test]
    fn an_archived_worktree_leaves_the_rail_until_it_is_brought_back(cx: &mut TestAppContext) {
        let (f, mut visual) = fixture(cx);
        let visual = &mut visual;
        expand(&f, visual, &[&f.managed]);
        f.window
            .update(visual, |shell, w, cx| {
                shell.select_rail_worktree(f.main.clone(), f.managed.clone(), w, cx);
                shell.run_rail_worktree_menu(
                    f.main.clone(),
                    f.managed.clone(),
                    "worktree-archive",
                    w,
                    cx,
                );
                // The main checkout is never archived.
                shell.archive_worktree(f.main.clone(), f.main.clone(), w, cx);
            })
            .unwrap();
        visual.run_until_parked();
        assert!(at(visual, format!("rail-worktree-{}", f.managed)).is_none());
        assert!(at(visual, format!("rail-worktree-{}", f.legacy)).is_some());
        f.window
            .update(visual, |shell, w, cx| {
                assert!(!shell.worktree_focus.contains_key(&f.main));
                assert!(shell.workspace.tab_of(f.in_worktree).is_none());
                let rows = shell.project_rail_tree_children(&f.main, cx);
                assert!(!shell.project_rail_children(&f.main, cx).iter().any(
                    |row| matches!(row, ProjectRailRow::Session { id, .. } if *id == f.in_worktree)
                ));
                assert!(!rows.iter().any(|row| matches!(row,
                    ProjectRailRow::Session { id, .. } | ProjectRailRow::WorktreeSession { id, .. }
                        if *id == f.in_worktree)));
                assert!(Path::new(&f.managed).is_dir(), "the folder stays");
                shell.open_archive(None, Some(crate::archive_view::Scope::Worktrees), w, cx);
                let view = shell.archive_view().unwrap();
                view.update(cx, |view, cx| {
                    assert_eq!(view.titles(), ["managed-one"]);
                    view.toggle_archive(0, cx);
                });
            })
            .unwrap();
        visual.run_until_parked();
        assert!(at(visual, format!("rail-worktree-{}", f.managed)).is_some());

        // The row's hover button archives it; opening one of its chats
        // brings it back as well.
        f.window
            .update(visual, |shell, w, cx| shell.close_archive(w, cx))
            .unwrap();
        visual.run_until_parked();
        let button = at(visual, format!("rail-worktree-archive-{}", f.managed)).unwrap();
        visual.simulate_mouse_move(button.center(), None, Default::default());
        visual.simulate_click(button.center(), Default::default());
        visual.run_until_parked();
        f.window
            .update(visual, |shell, w, cx| {
                assert_eq!(shell.workspace.archived_worktrees.len(), 1);
                shell.activate_session(f.in_worktree, w, cx);
                assert!(shell.workspace.archived_worktrees.is_empty());
            })
            .unwrap();
    }

    #[gpui::test]
    fn new_session_here_opens_a_chat_in_a_worktree_with_no_open_chat(cx: &mut TestAppContext) {
        let (f, mut visual) = fixture(cx);
        let visual = &mut visual;
        expand(&f, visual, &[]);

        // Select an empty worktree while the app already has other chats so
        // selecting it leaves the empty workspace showing (`active == None`).
        f.window
            .update(visual, |shell, w, cx| {
                assert!(!shell.order.is_empty());
                shell.select_rail_worktree(f.main.clone(), f.legacy.clone(), w, cx);
                assert_eq!(shell.worktree_focus[&f.main].path, f.legacy);
                assert!(shell.workspace.active.is_none());
            })
            .unwrap();
        visual.run_until_parked();

        let before = f
            .window
            .update(visual, |shell, _, _| shell.session_summaries.len())
            .unwrap();
        f.window
            .update(visual, |shell, w, cx| {
                shell.run_rail_worktree_menu(
                    f.main.clone(),
                    f.legacy.clone(),
                    "worktree-new-session",
                    w,
                    cx,
                )
            })
            .unwrap();
        visual.run_until_parked();

        let created = f
            .window
            .update(visual, |shell, _, cx| {
                let id = shell
                    .workspace
                    .active
                    .expect("a new chat comes to the front");
                assert_eq!(shell.session_summaries.len(), before + 1);
                assert_eq!(shell.session_working_copy(id, cx), f.legacy);
                id
            })
            .unwrap();

        // Running it again without typing reuses that blank chat.
        f.window
            .update(visual, |shell, w, cx| {
                shell.run_rail_worktree_menu(
                    f.main.clone(),
                    f.legacy.clone(),
                    "worktree-new-session",
                    w,
                    cx,
                )
            })
            .unwrap();
        visual.run_until_parked();
        f.window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.workspace.active, Some(created));
                assert_eq!(shell.session_summaries.len(), before + 1);
            })
            .unwrap();

        // Also works when the empty worktree was not yet selected.
        f.window
            .update(visual, |shell, w, cx| {
                shell.run_rail_worktree_menu(
                    f.main.clone(),
                    f.external.clone(),
                    "worktree-new-session",
                    w,
                    cx,
                )
            })
            .unwrap();
        visual.run_until_parked();
        f.window
            .update(visual, |shell, _, cx| {
                let id = shell
                    .workspace
                    .active
                    .expect("a new chat comes to the front");
                assert_eq!(shell.session_summaries.len(), before + 2);
                assert_eq!(shell.session_working_copy(id, cx), f.external);
            })
            .unwrap();
    }

    #[gpui::test]
    fn new_session_here_does_not_duplicate_a_pending_first_launch_blank(cx: &mut TestAppContext) {
        let (f, mut visual) = fixture(cx);
        let visual = &mut visual;
        expand(&f, visual, &[]);

        // Simulate a first launch with no chats anywhere so `select_worktree`
        // triggers `ensure_project_session` to create a pending blank.
        f.window
            .update(visual, |shell, _, _| {
                shell.order.clear();
                shell.session_summaries.clear();
                shell.sessions.clear();
                shell.workspace.tabs.clear();
                shell.workspace.active = None;
                shell.workspace.project = f.main.clone();
            })
            .unwrap();

        f.window
            .update(visual, |shell, w, cx| {
                shell.run_rail_worktree_menu(
                    f.main.clone(),
                    f.legacy.clone(),
                    "worktree-new-session",
                    w,
                    cx,
                )
            })
            .unwrap();
        visual.run_until_parked();

        f.window
            .update(visual, |shell, _, cx| {
                let id = shell
                    .workspace
                    .active
                    .expect("the pending blank comes to the front");
                assert_eq!(
                    shell.session_summaries.len(),
                    1,
                    "a single click never creates two chats"
                );
                assert_eq!(shell.session_working_copy(id, cx), f.legacy);
            })
            .unwrap();
    }

    #[gpui::test]
    fn the_worktree_menu_deletes_through_the_dialog_but_never_the_main_checkout(
        cx: &mut TestAppContext,
    ) {
        super::super::worktree_dialog::tests::bind(cx);
        let (f, mut visual) = fixture(cx);
        let visual = &mut visual;
        expand(&f, visual, &[]);
        let row = at(visual, format!("rail-worktree-{}", f.managed)).unwrap();
        visual.simulate_mouse_down(row.center(), MouseButton::Right, Default::default());
        visual.simulate_mouse_up(row.center(), MouseButton::Right, Default::default());
        visual.run_until_parked();
        f.window
            .update(visual, |shell, _, _| {
                assert!(shell.menu_open(&MenuTarget::RailWorktree {
                    project: f.main.clone(),
                    path: f.managed.clone(),
                }))
            })
            .unwrap();
        for action in ["open", "new-session", "copy-path"] {
            assert!(at(visual, format!("menu-action-worktree-{action}")).is_some());
        }
        assert!(visual.debug_bounds("menu-action-reveal").is_some());
        let delete = visual
            .debug_bounds("menu-action-worktree-delete")
            .expect("a worktree can be deleted");
        visual.simulate_click(delete.center(), Default::default());
        visual.run_until_parked();
        f.window
            .update(visual, |shell, _, _| {
                let dialog = shell.worktree_ui.delete.as_ref().expect("the dialog opens");
                assert_eq!(dialog.path, f.managed);
            })
            .unwrap();

        // The main checkout's menu has no Delete.
        f.window
            .update(visual, |shell, w, cx| {
                shell.worktree_ui.delete = None;
                shell.open_menu(
                    MenuTarget::RailWorktree {
                        project: f.main.clone(),
                        path: f.main.clone(),
                    },
                    Anchor::Point(gpui::point(px(300.), px(60.))),
                    w,
                    cx,
                );
            })
            .unwrap();
        visual.run_until_parked();
        assert!(visual.debug_bounds("menu-action-worktree-open").is_some());
        assert!(visual.debug_bounds("menu-action-worktree-delete").is_none());
        f.window
            .update(visual, |shell, w, cx| {
                shell.run_rail_worktree_menu(
                    f.main.clone(),
                    f.main.clone(),
                    "worktree-delete",
                    w,
                    cx,
                );
                assert!(shell.worktree_ui.delete.is_none());
            })
            .unwrap();
    }

    #[gpui::test]
    fn pending_creations_show_their_status_and_a_failed_one_offers_retry(cx: &mut TestAppContext) {
        let (f, mut visual) = fixture(cx);
        let visual = &mut visual;
        f.window
            .update(visual, |shell, _, _| {
                for (id, phase, error) in [
                    (901, Phase::CheckingOut { percent: Some(40) }, None),
                    (902, Phase::Resolving, Some("Base not found".to_owned())),
                ] {
                    shell.pending_worktrees.push(PendingWorktree {
                        id,
                        project: f.main.clone(),
                        display_name: format!("pending-{id}"),
                        phase,
                        error,
                        request: CreateRequest::new(Path::new(&f.main), "pending"),
                        setup: Default::default(),
                        origin: WorktreeOrigin::Rail,
                    });
                }
            })
            .unwrap();
        expand(&f, visual, &[]);
        assert!(visual.debug_bounds("rail-pending-worktree-901").is_some());
        assert!(visual.debug_bounds("rail-pending-status-901").is_some());
        assert!(
            visual.debug_bounds("rail-pending-retry-901").is_none(),
            "a running creation has nothing to retry"
        );
        f.window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.pending_worktrees[0].status(), "Checking out… 40%");
            })
            .unwrap();
        assert!(visual.debug_bounds("rail-pending-status-902").is_some());
        assert!(visual.debug_bounds("rail-pending-retry-902").is_some());
        let dismiss = visual.debug_bounds("rail-pending-dismiss-902").unwrap();
        visual.simulate_click(dismiss.center(), Default::default());
        visual.run_until_parked();
        f.window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.pending_worktrees.len(), 1);
                assert_eq!(shell.pending_worktrees[0].id, 901);
            })
            .unwrap();
        assert!(visual.debug_bounds("rail-pending-worktree-902").is_none());
    }

    fn add_session_in(
        shell: &mut Shell,
        project: &str,
        copy: Option<&str>,
        cx: &mut Context<Shell>,
    ) -> i64 {
        let mut summary = locked(&shell.store)
            .unwrap()
            .create("codex", project)
            .unwrap();
        summary.has_messages = true;
        let id = summary.id;
        shell.add(summary, cx);
        shell.session_summaries.get_mut(&id).unwrap().has_messages = true;
        shell.session_worktrees.insert(id, copy.map(str::to_owned));
        if let Some(view) = shell.sessions.get(&id) {
            view.update(cx, |v, _| {
                v.summary.has_messages = true;
                v.settings.worktree_cwd = copy.map(str::to_owned);
            });
        }
        id
    }

    #[gpui::test]
    fn clicking_a_rail_session_selects_its_worktree_and_preserves_the_previous_layout(
        cx: &mut TestAppContext,
    ) {
        let (f, mut visual) = fixture(cx);
        let visual = &mut visual;
        let (in_legacy, in_managed_other) = f
            .window
            .update(visual, |shell, _, cx| {
                (
                    add_session_in(shell, &f.main, Some(&f.legacy), cx),
                    add_session_in(shell, &f.main, Some(&f.managed), cx),
                )
            })
            .unwrap();
        expand(&f, visual, &[f.managed.as_str(), f.legacy.as_str()]);

        // Start in `f.legacy` with `in_legacy` open and active.
        let legacy_tab = f
            .window
            .update(visual, |shell, w, cx| {
                shell.select_rail_worktree(f.main.clone(), f.legacy.clone(), w, cx);
                shell.open(in_legacy, w, cx);
                assert_eq!(shell.worktree_focus[&f.main].path, f.legacy);
                assert_eq!(shell.workspace.active, Some(in_legacy));
                shell.workspace.tab_of(in_legacy).unwrap()
            })
            .unwrap();
        visual.run_until_parked();

        // Click the rail row of `f.in_worktree` (listed under `f.managed`).
        let row = at(visual, format!("rail-session-{}", f.in_worktree))
            .expect("worktree session row is drawn");
        visual.simulate_click(row.center(), Default::default());
        visual.run_until_parked();

        let rev_before = f
            .window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.workspace.project, f.main);
                let focus = &shell.worktree_focus[&f.main];
                assert_eq!(focus.path, f.managed);
                assert_eq!(focus.branch.as_deref(), Some("managed-one"));
                assert_eq!(shell.working_copy(), f.managed);
                assert_eq!(shell.workspace.active, Some(f.in_worktree));
                assert!(shell.in_sidebar_worktree_scope(f.in_worktree, cx));
                assert!(!shell.in_sidebar_worktree_scope(f.direct, cx));
                let tab = shell.workspace.tab_of(f.in_worktree).unwrap();
                assert_ne!(tab, legacy_tab);
                assert_eq!(
                    shell.workspace.tab_workspaces.get(&tab).map(String::as_str),
                    Some(f.managed.as_str())
                );
                assert_eq!(
                    shell.title_tab_scope(tab, cx),
                    Some(shell.scope_key(&f.main))
                );
                assert_eq!(shell.visible_tabs(cx), [TitleTab::Session(tab)]);
                assert_eq!(shell.workspace.tab_of(in_legacy), Some(legacy_tab));
                shell.navigation_revision
            })
            .unwrap();

        // Clicking another session in the already-selected worktree keeps the
        // focus and joins its group without an extra worktree switch.
        let other_row = at(visual, format!("rail-session-{in_managed_other}"))
            .expect("second managed session row is drawn");
        visual.simulate_click(other_row.center(), Default::default());
        visual.run_until_parked();

        let managed_tab = f
            .window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.worktree_focus[&f.main].path, f.managed);
                assert_eq!(shell.workspace.active, Some(in_managed_other));
                let tab = shell.workspace.tab_of(in_managed_other).unwrap();
                assert_eq!(shell.workspace.tab_of(f.in_worktree), Some(tab));
                assert_eq!(
                    shell.workspace.group_tabs(in_managed_other),
                    [f.in_worktree, in_managed_other]
                );
                assert_eq!(shell.visible_tabs(cx), [TitleTab::Session(tab)]);
                assert_eq!(shell.navigation_revision, rev_before + 1);
                tab
            })
            .unwrap();

        // Returning to `f.legacy` brings back `in_legacy` in its intact layout.
        let legacy_row = at(visual, format!("rail-worktree-{}", f.legacy)).unwrap();
        visual.simulate_click(legacy_row.center(), Default::default());
        visual.run_until_parked();

        f.window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.worktree_focus[&f.main].path, f.legacy);
                assert_eq!(shell.workspace.active, Some(in_legacy));
                assert_eq!(shell.workspace.tab_of(in_legacy), Some(legacy_tab));
                assert_eq!(shell.visible_tabs(cx), [TitleTab::Session(legacy_tab)]);
            })
            .unwrap();

        // Clicking a direct session of the project selects the main checkout.
        let direct_row =
            at(visual, format!("rail-session-{}", f.direct)).expect("direct session row is drawn");
        visual.simulate_click(direct_row.center(), Default::default());
        visual.run_until_parked();

        f.window
            .update(visual, |shell, _, cx| {
                assert!(!shell.worktree_focus.contains_key(&f.main));
                assert_eq!(shell.working_copy(), f.main);
                assert_eq!(shell.workspace.active, Some(f.direct));
                let tab = shell.workspace.tab_of(f.direct).unwrap();
                assert_ne!(tab, legacy_tab);
                assert_ne!(tab, managed_tab);
                assert_eq!(
                    shell.workspace.tab_workspaces.get(&tab).map(String::as_str),
                    Some(f.main.as_str())
                );
                assert_eq!(
                    shell.title_tab_scope(tab, cx),
                    Some(shell.scope_key(&f.main))
                );
            })
            .unwrap();

        // Cross-project: from another project, clicking a worktree session
        // switches to its project and selects that worktree.
        f.window
            .update(visual, |shell, w, cx| {
                shell.select_project("/work/another-project".into(), w, cx);
                assert_eq!(shell.workspace.project, "/work/another-project");
            })
            .unwrap();
        visual.run_until_parked();

        let managed_session_row = at(visual, format!("rail-session-{}", f.in_worktree)).unwrap();
        visual.simulate_click(managed_session_row.center(), Default::default());
        visual.run_until_parked();

        f.window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.workspace.project, f.main);
                assert_eq!(shell.worktree_focus[&f.main].path, f.managed);
                assert_eq!(shell.workspace.active, Some(f.in_worktree));
            })
            .unwrap();
    }

    #[gpui::test]
    fn clicking_a_subdirectory_unlisted_folder_or_subagent_rail_row_selects_its_checkout(
        cx: &mut TestAppContext,
    ) {
        use socode_core::tool::tasks::{AgentRun, AgentStep, Panel};
        use socode_core::tool::{ToolCall, ToolState};
        use socode_core::transcript::Row;

        let (f, mut visual) = fixture(cx);
        let visual = &mut visual;
        let sub_dir = format!("{}/nested/sub", f.managed);
        let (sub_session, unlisted_session) = f
            .window
            .update(visual, |shell, _, cx| {
                let sub = add_session_in(shell, &f.main, Some(&sub_dir), cx);
                let unlisted = add_session_in(shell, &f.main, Some(&f.external), cx);
                shell
                    .groups
                    .entry(f.main.clone())
                    .or_default()
                    .create_folder(&[f.direct], "notes".into());
                (sub, unlisted)
            })
            .unwrap();
        expand(&f, visual, &[f.managed.as_str(), f.legacy.as_str()]);

        // Start in `f.legacy`.
        f.window
            .update(visual, |shell, w, cx| {
                shell.select_rail_worktree(f.main.clone(), f.legacy.clone(), w, cx);
                assert_eq!(shell.worktree_focus[&f.main].path, f.legacy);
            })
            .unwrap();
        visual.run_until_parked();

        // A session in a subdirectory of `f.managed` selects `f.managed`.
        let sub_row = at(visual, format!("rail-session-{sub_session}"))
            .expect("subdirectory session row is listed under managed");
        visual.simulate_click(sub_row.center(), Default::default());
        visual.run_until_parked();

        f.window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.worktree_focus[&f.main].path, f.managed);
                assert_eq!(shell.workspace.active, Some(sub_session));
                let tab = shell.workspace.tab_of(sub_session).unwrap();
                assert_eq!(
                    shell.title_tab_scope(tab, cx),
                    Some(shell.scope_key(&f.main))
                );
            })
            .unwrap();

        // A session whose worktree is not listed selects the main checkout.
        let unlisted_row = at(visual, format!("rail-session-{unlisted_session}"))
            .expect("unlisted worktree session is listed directly under the project");
        visual.simulate_click(unlisted_row.center(), Default::default());
        visual.run_until_parked();

        f.window
            .update(visual, |shell, _, _| {
                assert!(!shell.worktree_focus.contains_key(&f.main));
                assert_eq!(shell.workspace.active, Some(unlisted_session));
            })
            .unwrap();

        // A folder's session selects the main checkout when a worktree was focused.
        f.window
            .update(visual, |shell, w, cx| {
                shell.select_rail_worktree(f.main.clone(), f.legacy.clone(), w, cx);
                assert_eq!(shell.worktree_focus[&f.main].path, f.legacy);
            })
            .unwrap();
        visual.run_until_parked();

        let folder_session =
            at(visual, format!("rail-session-{}", f.direct)).expect("folder session row is drawn");
        visual.simulate_click(folder_session.center(), Default::default());
        visual.run_until_parked();

        f.window
            .update(visual, |shell, _, _| {
                assert!(!shell.worktree_focus.contains_key(&f.main));
                assert_eq!(shell.workspace.active, Some(f.direct));
            })
            .unwrap();

        // A subagent row selects its parent session's checkout (`f.managed`).
        f.window
            .update(visual, |shell, w, cx| {
                let mut call = ToolCall::new("wt-call-1", "Agent");
                call.input = serde_json::json!({
                    "description": "Check worktree",
                    "prompt": "Inspect",
                    "subagent_type": "Explore",
                })
                .to_string();
                call.panel = Some(Panel::Agent(AgentRun {
                    ids: vec!["task-wt-call-1".into()],
                    agent_type: Some("Explore".into()),
                    steps: vec![AgentStep {
                        id: "s1".into(),
                        kind: "tool".into(),
                        text: "Read".into(),
                        state: Some(ToolState::Running),
                        ..AgentStep::default()
                    }],
                    ..AgentRun::default()
                }));
                let view = shell.sessions[&f.in_worktree].clone();
                view.update(cx, |chat, cx| {
                    chat.transcript.update(cx, |t, cx| {
                        let at = t.source_len();
                        t.streaming(true, cx);
                        t.patch_view_for_tests(
                            at,
                            vec![
                                Row {
                                    role: "user".into(),
                                    text: "Check".into(),
                                    first: true,
                                    sent_at: None,
                                },
                                Row {
                                    role: "tool".into(),
                                    text: serde_json::to_string(&call).unwrap(),
                                    first: true,
                                    sent_at: None,
                                },
                            ],
                            cx,
                        );
                    });
                    chat.publish_subagents(cx);
                });
                shell.expanded_subagents.insert(f.in_worktree);
                shell.select_rail_worktree(f.main.clone(), f.legacy.clone(), w, cx);
                shell.invalidate_chrome(cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();

        let subagent_row = at(visual, "rail-subagent-wt-call-1".into())
            .expect("subagent row under managed session is drawn");
        visual.simulate_click(subagent_row.center(), Default::default());
        visual.run_until_parked();

        f.window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.worktree_focus[&f.main].path, f.managed);
                assert_eq!(shell.workspace.active, Some(f.in_worktree));
                assert_eq!(
                    shell.sessions[&f.in_worktree]
                        .read(cx)
                        .open_subagent_id(cx)
                        .as_deref(),
                    Some("wt-call-1")
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn the_selected_worktree_is_framed_with_its_rows_as_one_plate(cx: &mut TestAppContext) {
        use socode_core::tool::tasks::{AgentRun, AgentStep, Panel};
        use socode_core::tool::{ToolCall, ToolState};
        use socode_core::transcript::Row;

        let (f, mut visual) = fixture(cx);
        let visual = &mut visual;
        let (in_legacy, second_managed) = f
            .window
            .update(visual, |shell, _, cx| {
                (
                    add_session_in(shell, &f.main, Some(&f.legacy), cx),
                    add_session_in(shell, &f.main, Some(&f.managed), cx),
                )
            })
            .unwrap();
        expand(&f, visual, &[f.managed.as_str(), f.legacy.as_str()]);

        // With the main checkout selected, no worktree has a plate.
        let (row_count_main, project_ix) = f
            .window
            .update(visual, |shell, w, cx| {
                shell.select_project(f.main.clone(), w, cx);
                assert!(!shell.worktree_focus.contains_key(&f.main));
                let ix = shell
                    .workspace
                    .projects
                    .iter()
                    .position(|p| *p == f.main)
                    .unwrap();
                (shell.project_rail_list.rows.len(), ix)
            })
            .unwrap();
        visual.run_until_parked();
        assert!(at(visual, format!("rail-worktree-plate-top-{}", f.managed)).is_none());
        assert!(at(visual, format!("rail-worktree-plate-only-{}", f.managed)).is_none());
        assert!(at(visual, format!("rail-worktree-plate-top-{}", f.legacy)).is_none());
        let worktree_height_before = at(visual, format!("rail-worktree-{}", f.managed))
            .unwrap()
            .size
            .height;

        // Click `f.in_worktree` to select `f.managed` and make `f.in_worktree` active.
        let session_btn = at(visual, format!("rail-session-{}", f.in_worktree)).unwrap();
        visual.simulate_click(session_btn.center(), Default::default());
        visual.simulate_mouse_move(gpui::point(px(5.), px(5.)), None, Default::default());
        visual.run_until_parked();
        visual.refresh().unwrap();

        // Check row order under `f.managed` (newest first): `second_managed` then `f.in_worktree`.
        let (first_session, last_session, row_count_selected) = f
            .window
            .update(visual, |shell, _, _| {
                let sessions: Vec<i64> = shell
                    .project_rail_list
                    .rows
                    .iter()
                    .filter_map(|r| match r {
                        ProjectRailRow::WorktreeSession { id, .. }
                            if *id == f.in_worktree || *id == second_managed =>
                        {
                            Some(*id)
                        }
                        _ => None,
                    })
                    .collect();
                assert_eq!(sessions.len(), 2);
                (sessions[0], sessions[1], shell.project_rail_list.rows.len())
            })
            .unwrap();
        assert_eq!(
            row_count_selected, row_count_main,
            "the plate does not change the list's item count"
        );

        let top = at(visual, format!("rail-worktree-plate-top-{}", f.managed))
            .expect("the selected worktree's row opens the plate");
        let mid = at(
            visual,
            format!("rail-worktree-plate-row-session-{first_session}"),
        )
        .expect("a middle session carries a plate slice");
        let bottom = at(
            visual,
            format!("rail-worktree-plate-bottom-session-{last_session}"),
        )
        .expect("the last session closes the plate");

        // All slices align into one continuous plate inside the project's card.
        assert_eq!(top.left(), mid.left());
        assert_eq!(top.left(), bottom.left());
        assert_eq!(top.right(), mid.right());
        assert_eq!(top.right(), bottom.right());
        assert!((top.bottom() - mid.top()).abs() < px(0.5));
        assert!((mid.bottom() - bottom.top()).abs() < px(0.5));
        let card = at(visual, format!("rail-card-row-{project_ix}")).unwrap();
        let wt_btn = at(visual, format!("rail-worktree-{}", f.managed)).unwrap();
        assert_eq!(
            wt_btn.size.height, worktree_height_before,
            "the plate does not change row height"
        );
        assert!(card.left() < top.left() && top.right() < card.right());
        assert!(top.left() < wt_btn.left() && wt_btn.right() < top.right());

        // Inside the plate, the active session still paints its own selection fill.
        let active_bounds = at(visual, format!("rail-session-{}", f.in_worktree)).unwrap();
        let has_session_fill = f
            .window
            .update(visual, |_, window, _| {
                let scale = window.scale_factor();
                window.painted_quads().into_iter().any(|quad| {
                    (quad.bounds.left().0 - f32::from(active_bounds.left()) * scale).abs() < 1.
                        && (quad.bounds.top().0 - f32::from(active_bounds.top()) * scale).abs() < 1.
                        && (quad.bounds.size.width.0 - f32::from(active_bounds.size.width) * scale)
                            .abs()
                            < 1.
                        && (quad.bounds.size.height.0
                            - f32::from(active_bounds.size.height) * scale)
                            .abs()
                            < 1.
                        && quad
                            .background
                            .as_solid()
                            .is_some_and(|color| (color.a - 0.1).abs() < 0.001)
                })
            })
            .unwrap();
        assert!(
            has_session_fill,
            "the active session keeps its own selection fill inside the plate"
        );

        // Other worktrees and the project's direct sessions carry no plate.
        assert!(at(visual, format!("rail-worktree-plate-top-{}", f.legacy)).is_none());
        assert!(at(visual, format!("rail-worktree-plate-only-{}", f.legacy)).is_none());
        assert!(
            at(
                visual,
                format!("rail-worktree-plate-bottom-session-{in_legacy}")
            )
            .is_none()
        );
        assert!(
            at(
                visual,
                format!("rail-worktree-plate-row-session-{}", f.direct)
            )
            .is_none()
        );
        assert!(
            at(
                visual,
                format!("rail-worktree-plate-bottom-session-{}", f.direct)
            )
            .is_none()
        );

        // Expanded subagents under the last session extend the plate so the last
        // subagent closes it instead.
        f.window
            .update(visual, |shell, _, cx| {
                let mut call = ToolCall::new("plate-sub-1", "Agent");
                call.input = serde_json::json!({
                    "description": "Frame subagent",
                    "prompt": "Inspect",
                    "subagent_type": "Explore",
                })
                .to_string();
                call.panel = Some(Panel::Agent(AgentRun {
                    ids: vec!["task-plate-sub-1".into()],
                    agent_type: Some("Explore".into()),
                    steps: vec![AgentStep {
                        id: "s1".into(),
                        kind: "tool".into(),
                        text: "Read".into(),
                        state: Some(ToolState::Running),
                        ..AgentStep::default()
                    }],
                    ..AgentRun::default()
                }));
                let view = shell.sessions[&last_session].clone();
                view.update(cx, |chat, cx| {
                    chat.transcript.update(cx, |t, cx| {
                        let at = t.source_len();
                        t.streaming(true, cx);
                        t.patch_view_for_tests(
                            at,
                            vec![
                                Row {
                                    role: "user".into(),
                                    text: "Go".into(),
                                    first: true,
                                    sent_at: None,
                                },
                                Row {
                                    role: "tool".into(),
                                    text: serde_json::to_string(&call).unwrap(),
                                    first: true,
                                    sent_at: None,
                                },
                            ],
                            cx,
                        );
                    });
                    chat.publish_subagents(cx);
                });
                shell.expanded_subagents.insert(last_session);
                shell.invalidate_chrome(cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        assert!(
            at(
                visual,
                format!("rail-worktree-plate-row-session-{last_session}")
            )
            .is_some(),
            "the session is no longer the bottom slice once its subagent is open"
        );
        assert!(
            at(
                visual,
                "rail-worktree-plate-bottom-subagent-plate-sub-1".into()
            )
            .is_some(),
            "the last subagent closes the plate"
        );

        // Collapsing the selected worktree frames only its single row.
        f.window
            .update(visual, |shell, _, cx| {
                shell.toggle_rail_worktree_expanded(&f.managed, cx);
                shell.invalidate_chrome(cx);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        assert!(
            at(visual, format!("rail-worktree-plate-only-{}", f.managed)).is_some(),
            "collapsed selected worktree is framed as its single row"
        );
        assert!(at(visual, format!("rail-worktree-plate-top-{}", f.managed)).is_none());
        assert!(
            at(
                visual,
                format!("rail-worktree-plate-row-session-{first_session}")
            )
            .is_none()
        );

        // Switching to another project removes the plate from `f.main`'s worktree.
        f.window
            .update(visual, |shell, w, cx| {
                shell.select_project("/work/another-project".into(), w, cx);
            })
            .unwrap();
        visual.run_until_parked();
        assert!(at(visual, format!("rail-worktree-plate-only-{}", f.managed)).is_none());
        assert!(at(visual, format!("rail-worktree-plate-top-{}", f.managed)).is_none());

        // With many sessions in the selected worktree, its "N more…" row closes the plate.
        f.window
            .update(visual, |shell, w, cx| {
                shell.expanded_subagents.clear();
                for _ in 0..MAX_WORKTREE_SESSIONS {
                    add_session_in(shell, &f.main, Some(&f.managed), cx);
                }
                shell.toggle_rail_worktree_expanded(&f.managed, cx);
                shell.select_rail_worktree(f.main.clone(), f.managed.clone(), w, cx);
            })
            .unwrap();
        visual.run_until_parked();
        assert!(at(visual, format!("rail-worktree-plate-top-{}", f.managed)).is_some());
        assert!(
            at(
                visual,
                format!("rail-worktree-plate-bottom-more-{}", f.managed)
            )
            .is_some(),
            "the worktree's 'N more…' row closes the plate"
        );
    }

    #[gpui::test]
    fn a_worktrees_terminals_are_listed_under_it_and_direct_ones_stay_on_the_project(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            crate::shell::bind_keys(cx);
            crate::terminal::bind(cx);
        });
        let (f, mut visual) = fixture(cx);
        let visual = &mut visual;
        let sub = format!("{}/sub", f.managed);
        let pane_worktree = -1_i64;
        let pane_main = -2_i64;
        f.window
            .update(visual, |shell, _, _| {
                shell.workspace.docks.insert(
                    f.main.clone(),
                    crate::workspace::TerminalDock {
                        open: false,
                        terminals: vec![
                            f.main.clone(),
                            f.managed.clone(),
                            sub.clone(),
                            f.external.clone(),
                        ],
                        active: 0,
                        ..Default::default()
                    },
                );
                shell.workspace.terminal_panes.insert(
                    pane_worktree,
                    crate::workspace::TerminalPane {
                        owner: f.in_worktree,
                        cwd: f.managed.clone(),
                    },
                );
                shell.workspace.terminal_panes.insert(
                    pane_main,
                    crate::workspace::TerminalPane {
                        owner: f.direct,
                        cwd: f.main.clone(),
                    },
                );
                shell.workspace.tabs.push(pane_worktree);
                shell.workspace.tabs.push(pane_main);
            })
            .unwrap();
        expand(&f, visual, &[f.managed.as_str()]);

        let children = |visual: &mut VisualTestContext| {
            f.window
                .update(visual, |shell, _, cx| {
                    shell.project_rail_tree_children(&f.main, cx)
                })
                .unwrap()
        };
        let rows = children(visual);
        let pos = |pred: &dyn Fn(&ProjectRailRow) -> bool| rows.iter().position(pred);
        let managed = pos(&|r| {
            matches!(r, ProjectRailRow::Worktree { path, sessions: 1, .. } if *path == f.managed)
        })
        .expect("the worktree keeps counting sessions only");
        let session = pos(
            &|r| matches!(r, ProjectRailRow::WorktreeSession { id, .. } if *id == f.in_worktree),
        )
        .unwrap();
        let legacy =
            pos(&|r| matches!(r, ProjectRailRow::Worktree { path, .. } if *path == f.legacy))
                .unwrap();
        let dock_worktree = pos(&|r| {
            matches!(
                r,
                ProjectRailRow::Terminal {
                    source: RailTerminal::Dock(1),
                    nested: true,
                    ..
                }
            )
        })
        .unwrap();
        let dock_sub = pos(&|r| {
            matches!(
                r,
                ProjectRailRow::Terminal {
                    source: RailTerminal::Dock(2),
                    nested: true,
                    ..
                }
            )
        })
        .unwrap();
        let title_worktree = pos(&|r| {
            matches!(
                r,
                ProjectRailRow::Terminal {
                    source: RailTerminal::Pane(p),
                    nested: true,
                    ..
                } if *p == pane_worktree
            )
        })
        .unwrap();
        let dock_main = pos(&|r| {
            matches!(
                r,
                ProjectRailRow::Terminal {
                    source: RailTerminal::Dock(0),
                    nested: false,
                    ..
                }
            )
        })
        .unwrap();
        let dock_external = pos(&|r| {
            matches!(
                r,
                ProjectRailRow::Terminal {
                    source: RailTerminal::Dock(3),
                    nested: false,
                    ..
                }
            )
        })
        .unwrap();
        let title_main = pos(&|r| {
            matches!(
                r,
                ProjectRailRow::Terminal {
                    source: RailTerminal::Pane(p),
                    nested: false,
                    ..
                } if *p == pane_main
            )
        })
        .unwrap();

        assert_eq!(session, managed + 1);
        assert_eq!(dock_worktree, session + 1);
        assert_eq!(dock_sub, dock_worktree + 1);
        assert_eq!(title_worktree, dock_sub + 1);
        let last_worktree_row = title_worktree.max(legacy);
        assert!(
            dock_main > last_worktree_row
                && dock_external > last_worktree_row
                && title_main > last_worktree_row,
            "main-checkout and unlisted-worktree terminals stay direct children of the project"
        );
        assert_eq!(
            rows.iter()
                .filter(|r| matches!(r, ProjectRailRow::Terminal { .. }))
                .count(),
            6,
            "each terminal is listed once"
        );

        // Nested terminals are indented like the worktree's sessions.
        let nested_session_bounds = at(visual, format!("rail-session-{}", f.in_worktree)).unwrap();
        let nested_dock_bounds = at(visual, format!("rail-terminal-{}-1", f.main)).unwrap();
        let direct_dock_bounds = at(visual, format!("rail-terminal-{}-0", f.main)).unwrap();
        let nested_pane_bounds = at(visual, format!("rail-terminal-pane-{pane_worktree}")).unwrap();
        let direct_pane_bounds = at(visual, format!("rail-terminal-pane-{pane_main}")).unwrap();
        assert_eq!(nested_dock_bounds.left(), nested_session_bounds.left());
        assert!(nested_dock_bounds.left() > direct_dock_bounds.left());
        assert_eq!(nested_pane_bounds.left(), nested_session_bounds.left());
        assert!(nested_pane_bounds.left() > direct_pane_bounds.left());

        // Clicking a nested dock terminal focuses its original dock index.
        visual.simulate_click(nested_dock_bounds.center(), Default::default());
        visual.run_until_parked();
        f.window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.workspace.project, f.main);
                let dock = &shell.workspace.docks[&f.main];
                assert!(dock.open);
                assert_eq!(dock.active, 1);
            })
            .unwrap();

        // Clicking a nested title terminal opens that pane.
        let nested_pane_bounds = at(visual, format!("rail-terminal-pane-{pane_worktree}")).unwrap();
        visual.simulate_click(nested_pane_bounds.center(), Default::default());
        visual.run_until_parked();
        f.window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.workspace.active, Some(pane_worktree));
            })
            .unwrap();

        // Collapsing the worktree hides its terminals together with its sessions.
        f.window
            .update(visual, |shell, _, cx| {
                shell.toggle_rail_worktree_expanded(&f.managed, cx);
                shell.invalidate_chrome(cx);
            })
            .unwrap();
        visual.run_until_parked();
        let collapsed = children(visual);
        for hidden in [
            RailTerminal::Dock(1),
            RailTerminal::Dock(2),
            RailTerminal::Pane(pane_worktree),
        ] {
            assert!(
                !collapsed.iter().any(|r| matches!(
                    r,
                    ProjectRailRow::Terminal { source, .. } if *source == hidden
                )),
                "collapsed worktree hides {hidden:?}"
            );
        }
        for direct_source in [
            RailTerminal::Dock(0),
            RailTerminal::Dock(3),
            RailTerminal::Pane(pane_main),
        ] {
            assert!(collapsed.iter().any(|r| matches!(
                r,
                ProjectRailRow::Terminal {
                    source,
                    nested: false,
                    ..
                } if *source == direct_source
            )));
        }

        // Expanding it again restores its terminals.
        f.window
            .update(visual, |shell, _, cx| {
                shell.toggle_rail_worktree_expanded(&f.managed, cx);
                shell.invalidate_chrome(cx);
            })
            .unwrap();
        visual.run_until_parked();
        assert!(children(visual).iter().any(|r| matches!(
            r,
            ProjectRailRow::Terminal {
                source: RailTerminal::Dock(1),
                nested: true,
                ..
            }
        )));

        // Once the worktree is no longer listed, its terminals fall back under the project.
        f.window
            .update(visual, |shell, _, cx| {
                shell
                    .rail_worktrees
                    .lists
                    .get_mut(&f.main)
                    .unwrap()
                    .trees
                    .clear();
                shell.projects_frame.update(cx, |_, cx| cx.notify());
            })
            .unwrap();
        visual.run_until_parked();
        let fallback = children(visual);
        for source in [
            RailTerminal::Dock(0),
            RailTerminal::Dock(1),
            RailTerminal::Dock(2),
            RailTerminal::Dock(3),
            RailTerminal::Pane(pane_worktree),
            RailTerminal::Pane(pane_main),
        ] {
            assert!(fallback.iter().any(|r| matches!(
                r,
                ProjectRailRow::Terminal {
                    source: s,
                    nested: false,
                    ..
                } if *s == source
            )));
        }
    }

    #[gpui::test]
    fn worktree_terminals_follow_more_and_carry_last_when_final(cx: &mut TestAppContext) {
        let (f, mut visual) = fixture(cx);
        let visual = &mut visual;
        f.window
            .update(visual, |shell, _, cx| {
                for _ in 0..10 {
                    let mut summary = locked(&shell.store)
                        .unwrap()
                        .create("codex", &f.main)
                        .unwrap();
                    summary.has_messages = true;
                    let id = summary.id;
                    shell.add(summary, cx);
                    shell.session_summaries.get_mut(&id).unwrap().has_messages = true;
                    shell.session_worktrees.insert(id, Some(f.managed.clone()));
                    if let Some(view) = shell.sessions.get(&id) {
                        view.update(cx, |v, _| {
                            v.summary.has_messages = true;
                            v.settings.worktree_cwd = Some(f.managed.clone());
                        });
                    }
                }
                shell.workspace.docks.insert(
                    f.main.clone(),
                    crate::workspace::TerminalDock {
                        open: false,
                        terminals: vec![f.managed.clone()],
                        active: 0,
                        ..Default::default()
                    },
                );
            })
            .unwrap();
        expand(&f, visual, &[f.managed.as_str()]);
        // Keep only `f.managed` so its terminal is the project's final row.
        f.window
            .update(visual, |shell, _, cx| {
                shell
                    .rail_worktrees
                    .lists
                    .get_mut(&f.main)
                    .unwrap()
                    .trees
                    .retain(|t| t.path == f.managed);
                shell.projects_frame.update(cx, |_, cx| cx.notify());
            })
            .unwrap();
        visual.run_until_parked();

        let rows = f
            .window
            .update(visual, |shell, _, cx| {
                shell.project_rail_tree_children(&f.main, cx)
            })
            .unwrap();
        let more = rows
            .iter()
            .position(|r| {
                matches!(
                    r,
                    ProjectRailRow::More {
                        hidden: 3,
                        worktree: Some(path),
                        ..
                    } if *path == f.managed
                )
            })
            .expect("the worktree still trims its sessions behind More");
        assert_eq!(more + 2, rows.len());
        assert!(matches!(
            rows.last(),
            Some(ProjectRailRow::Terminal {
                source: RailTerminal::Dock(0),
                nested: true,
                last: true,
                ..
            })
        ));
        // A selected worktree's frame takes its terminals in.
        f.window
            .update(visual, |shell, w, cx| {
                shell.select_rail_worktree(f.main.clone(), f.managed.clone(), w, cx);
            })
            .unwrap();
        visual.run_until_parked();
        assert!(
            at(
                visual,
                format!("rail-worktree-plate-row-more-{}", f.managed)
            )
            .is_some()
        );
        assert!(
            at(
                visual,
                format!("rail-worktree-plate-bottom-terminal-{}-0", f.main)
            )
            .is_some(),
            "the worktree's last terminal closes the frame"
        );
        // Only the final row carries `last`.
        assert!(rows[..rows.len() - 1].iter().all(|r| !matches!(
            r,
            ProjectRailRow::Session { last: true, .. }
                | ProjectRailRow::Terminal { last: true, .. }
                | ProjectRailRow::More { last: true, .. }
                | ProjectRailRow::Worktree { last: true, .. }
                | ProjectRailRow::WorktreeSession { last: true, .. }
                | ProjectRailRow::Folder { last: true, .. }
                | ProjectRailRow::PendingWorktree { last: true, .. }
                | ProjectRailRow::NewSession { last: true, .. }
                | ProjectRailRow::Subagent { last: true, .. }
        )));
    }

    #[gpui::test]
    fn hovering_a_rail_session_title_shows_its_full_title_in_a_tooltip(cx: &mut TestAppContext) {
        let (f, mut visual) = fixture(cx);
        let visual = &mut visual;
        let direct_title = "Lead: Text appears up to a second late after leaving full screen and the window redraws";
        let worktree_title = "Worktree: Investigate why long session titles wrap cleanly inside the shared chrome tooltip";
        let other = f
            .window
            .update(visual, |shell, _, cx| {
                let other = add_session_in(shell, &f.main, None, cx);
                for (id, title) in [
                    (f.direct, direct_title),
                    (f.in_worktree, worktree_title),
                    (other, "Short"),
                ] {
                    shell.session_summaries.get_mut(&id).unwrap().title = title.into();
                    if let Some(view) = shell.sessions.get(&id) {
                        view.update(cx, |v, _| v.summary.title = title.into());
                    }
                }
                other
            })
            .unwrap();
        expand(&f, visual, &[f.managed.as_str()]);

        let hover = |visual: &mut VisualTestContext, position: gpui::Point<Pixels>| {
            visual.simulate_mouse_move(position, None, gpui::Modifiers::default());
            visual
                .executor()
                .advance_clock(std::time::Duration::from_secs(2));
            visual.run_until_parked();
            visual.refresh().unwrap();
        };

        assert!(visual.debug_bounds("theme-tip").is_none());

        // Short titles show the tooltip too, on a single line.
        let other_title_bounds =
            at(visual, format!("rail-session-title-{other}")).expect("other title is drawn");
        hover(visual, other_title_bounds.center());
        let short_tip = visual
            .debug_bounds("theme-tip")
            .expect("hovering a short session title shows a tooltip");

        // Moving away clears the tooltip before hovering the next title.
        hover(visual, gpui::point(px(900.), px(600.)));
        assert!(visual.debug_bounds("theme-tip").is_none());

        // Hovering a long session title directly under the project shows the
        // shared tooltip wrapped within 360pt.
        let direct_title_bounds = at(visual, format!("rail-session-title-{}", f.direct))
            .expect("direct session title is drawn");
        hover(visual, direct_title_bounds.center());
        let direct_tip = visual
            .debug_bounds("theme-tip")
            .expect("hovering the direct session title shows a tooltip");
        assert!(
            direct_tip.size.width <= px(360.),
            "the tooltip stays within the shared 360pt max width: {direct_tip:?}"
        );
        assert!(
            direct_tip.size.height > short_tip.size.height,
            "a long title wraps onto more than one line: {direct_tip:?} vs {short_tip:?}"
        );

        hover(visual, gpui::point(px(900.), px(600.)));
        assert!(visual.debug_bounds("theme-tip").is_none());

        // Hovering a session listed under an expanded worktree also shows the tooltip.
        let worktree_title_bounds = at(visual, format!("rail-session-title-{}", f.in_worktree))
            .expect("worktree session title is drawn");
        hover(visual, worktree_title_bounds.center());
        let worktree_tip = visual
            .debug_bounds("theme-tip")
            .expect("hovering the worktree session title shows a tooltip");
        assert!(
            worktree_tip.size.width <= px(360.),
            "the worktree tooltip stays within the shared 360pt max width: {worktree_tip:?}"
        );
        assert!(
            worktree_tip.size.height > short_tip.size.height,
            "a long worktree title wraps onto more than one line: {worktree_tip:?} vs {short_tip:?}"
        );

        // Hovering the status / archive area (outside the title) or the mark shows no tooltip.
        let other_title_bounds =
            at(visual, format!("rail-session-title-{other}")).expect("other title is drawn");
        let other_archive_bounds =
            at(visual, format!("rail-archive-{other}")).expect("other archive button is drawn");
        assert!(!other_title_bounds.contains(&other_archive_bounds.center()));
        hover(visual, other_archive_bounds.center());
        assert!(
            visual.debug_bounds("theme-tip").is_none(),
            "hovering the status or archive area does not show the title tooltip"
        );
        let other_mark_bounds =
            at(visual, format!("rail-session-mark-{other}")).expect("other mark is drawn");
        assert!(!other_title_bounds.contains(&other_mark_bounds.center()));
        hover(visual, other_mark_bounds.center());
        assert!(
            visual.debug_bounds("theme-tip").is_none(),
            "hovering the provider/status mark does not show the title tooltip"
        );

        // Clicking the title still opens the session.
        let target_title = at(visual, format!("rail-session-title-{}", f.in_worktree)).unwrap();
        visual.simulate_click(target_title.center(), gpui::Modifiers::default());
        visual.run_until_parked();
        f.window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.workspace.active, Some(f.in_worktree));
            })
            .unwrap();
        let target_direct = at(visual, format!("rail-session-title-{}", f.direct)).unwrap();
        visual.simulate_click(target_direct.center(), gpui::Modifiers::default());
        visual.run_until_parked();
        f.window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.workspace.active, Some(f.direct));
            })
            .unwrap();

        // While renaming in the rail, the row has no title tooltip.
        f.window
            .update(visual, |shell, w, cx| {
                shell.start_rename_in(
                    session_groups::RenameTarget::Session(f.direct),
                    session_groups::RenameHost::Rail,
                    w,
                    cx,
                );
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        assert!(at(visual, format!("rail-session-title-{}", f.direct)).is_none());
        let renaming_row = at(visual, format!("rail-session-{}", f.direct)).unwrap();
        hover(visual, renaming_row.center());
        assert!(
            visual.debug_bounds("theme-tip").is_none(),
            "renaming a session row shows no title tooltip"
        );
    }
}
