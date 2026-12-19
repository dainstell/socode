//! The Start dialog (docs/native/sprint-board.md, "Start a card"): which
//! project and chat a card goes to, whether a new branch named for the card
//! (`<name>/#<id>`) is made from a base, in the checkout or in a worktree of
//! its own, and what changes in the card's tracker. The form is usable at once; the
//! card's details and the repository's branches load on the background
//! executor. `integrations::start::plan` checks the choices and works out
//! the steps, which the shell runs (`shell/start_card.rs`).
use super::live_client;
use crate::{
    input::{self, Input},
    pickers::{ProjectPicked, ProjectPicker},
    popover::{Anchor, AnchorSlot, Menu, MenuAction, MenuEvent, MenuItem, menu_popover, popover},
    pr_metadata::{BuildItems, SearchMenu},
    theme::*,
};
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, Role,
    SharedString, Subscription, Task, Window, div, prelude::*, px, rgb,
};
use socode_core::{
    integrations::{
        BoardRoles, BoardSchema, Cache, ItemDetail, Provider, StatusKey, TrackerBinding, branch,
        sprint::{Card, Sprint},
        start::{ChatTarget, StartChoices, StartContext, StartPlan, StartPrefs},
        writeback,
    },
    worktree,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};

/// Updates the first message carries.
const UPDATES: usize = 10;
/// Branches the base menu lists for one search.
const BRANCHES: usize = 50;
const WIDTH: f32 = 520.;
const ERROR: u32 = 0xf87171;

/// The card the dialog opens on.
#[derive(Clone, Debug)]
pub(crate) struct Seed {
    /// The tracker the card lives in.
    pub provider: Provider,
    pub item_id: String,
    pub board_id: String,
    /// Shown until the card loads.
    pub title: String,
    /// The board's card, when the Sprint board shows it.
    pub card: Option<Card>,
    pub sprint: Option<Sprint>,
    /// Where to start when no open project binds the board (an Inbox
    /// item's project).
    pub project: Option<String>,
}

/// An open chat of a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OpenChat {
    pub id: i64,
    pub title: String,
}

/// What the shell hands the dialog.
pub(crate) struct Setup {
    pub seed: Seed,
    pub data_dir: Option<PathBuf>,
    /// The open projects.
    pub projects: Vec<String>,
    /// The project in front.
    pub active: String,
    /// Each project's open chats, newest first.
    pub chats: HashMap<String, Vec<OpenChat>>,
    /// A chat already working on the card, and its branch.
    pub existing: Option<(i64, Option<String>)>,
}

/// A checked start, for the shell to run.
#[derive(Clone, Debug)]
pub(crate) struct Launch {
    pub plan: StartPlan,
    pub project: String,
    /// The open chat the card goes to ([`ChatTarget::OpenChat`]).
    pub chat: Option<i64>,
    /// The new chat's title.
    pub title: String,
    pub url: String,
    pub data_dir: Option<PathBuf>,
    /// The remembered branch prefix before this start; kept when no branch
    /// is made.
    pub prefix: String,
}

pub(crate) enum DialogEvent {
    Start(Box<Launch>),
    /// Go to the chat already working on the card.
    Continue(i64),
    Cancel,
}

/// The Git work a start begins with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum GitStep {
    /// A worktree in `folder` on the new `branch`.
    Worktree {
        folder: String,
        branch: String,
        base: Option<String>,
    },
    /// The new branch, switched to in the project's checkout.
    Branch { name: String, base: Option<String> },
    /// Stay on the current branch.
    None,
}

/// What `plan` asks Git for.
pub(crate) fn git_step(plan: &StartPlan) -> GitStep {
    match (&plan.branch, &plan.worktree_folder) {
        (Some(branch), Some(folder)) => GitStep::Worktree {
            folder: folder.clone(),
            branch: branch.clone(),
            base: plan.base.clone(),
        },
        (Some(name), None) => GitStep::Branch {
            name: name.clone(),
            base: plan.base.clone(),
        },
        _ => GitStep::None,
    }
}

/// The project to start in: the open one whose binding names the board,
/// else the seed's, else the one in front.
pub(crate) fn pick_project(bound: Option<&str>, seed: Option<&str>, active: &str) -> String {
    bound
        .or(seed)
        .filter(|p| !p.is_empty())
        .unwrap_or(active)
        .to_owned()
}

/// A card made from the seed alone, for the prefill before the card loads.
fn placeholder(seed: &Seed) -> Card {
    Card {
        provider: seed.provider,
        id: seed.item_id.clone(),
        board_id: seed.board_id.clone(),
        title: seed.title.clone(),
        url: String::new(),
        group: None,
        status: None,
        done: false,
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

/// What the background read of the card brought.
#[derive(Clone, Debug)]
struct Loaded {
    detail: ItemDetail,
    card: Card,
    binding: Option<TrackerBinding>,
    /// The open project whose binding names the board.
    bound_project: Option<String>,
    roles: BoardRoles,
    schema: Option<BoardSchema>,
    me: Option<String>,
    /// The tracker could not be asked; the saved card stands in.
    offline: bool,
}

fn load(seed: &Seed, data_dir: Option<&Path>, projects: &[String]) -> Result<Loaded, String> {
    let bound = projects.iter().find_map(|project| {
        let (_, config) = writeback::find_config(Path::new(project))?;
        let (provider, binding) = config.into_binding()?;
        (provider == seed.provider && binding.works_from(&seed.board_id))
            .then(|| (project.clone(), binding))
    });
    let cache = data_dir.map(|dir| Cache::new(dir, seed.provider));
    let me = cache.as_ref().and_then(Cache::account).map(|a| a.id);
    let snapshot = cache.as_ref().and_then(|c| c.board(&seed.board_id));
    let project = (bound.as_ref().map(|(p, _)| p.clone()))
        .or_else(|| seed.project.clone())
        .map(std::path::PathBuf::from);
    let client = live_client(seed.provider, project.as_deref()).ok();
    let live = match &client {
        Some(client) => client
            .item_detail(&seed.item_id, UPDATES)
            .map_err(|e| e.to_string()),
        None => Err(format!("{} is not connected.", seed.provider.label())),
    };
    let saved = (snapshot.as_ref())
        .and_then(|s| s.items.iter().find(|i| i.id == seed.item_id))
        .cloned();
    let (detail, offline) = match (live, saved) {
        (Ok(detail), _) => (detail, false),
        (Err(_), Some(item)) => (
            ItemDetail {
                item,
                description: String::new(),
                comments: Vec::new(),
                subitems: Vec::new(),
                files: Vec::new(),
            },
            true,
        ),
        (Err(error), None) => return Err(format!("Could not read the card. {error}")),
    };
    let schema = snapshot
        .map(|s| s.schema)
        .or_else(|| client.as_ref().and_then(|c| c.schema(&seed.board_id).ok()));
    let binding = bound.as_ref().map(|(_, b)| b.clone());
    let roles = match (&binding, &schema) {
        (Some(binding), Some(schema)) => binding.roles_for(schema),
        (None, Some(schema)) => BoardRoles::detect(schema),
        _ => BoardRoles::default(),
    };
    let card = match &seed.card {
        Some(card) => card.clone(),
        None => {
            let empty = BoardSchema::default();
            let done = binding.as_ref().and_then(|b| b.label_for(StatusKey::Done));
            let mut card = Card::from_item(
                &detail.item,
                schema.as_ref().unwrap_or(&empty),
                &roles,
                done,
            );
            if card.board_id.is_empty() {
                card.board_id = seed.board_id.clone();
            }
            card
        }
    };
    Ok(Loaded {
        detail,
        card,
        bound_project: bound.map(|(p, _)| p),
        binding,
        roles,
        schema,
        me,
        offline,
    })
}

/// What the dialog knows of a project's repository.
#[derive(Clone, Debug, Default)]
struct Repo {
    is_repo: bool,
    /// The detected default base (`origin/HEAD`, `origin/main`, …).
    base: Option<String>,
    /// Local branches first, then remote ones as `origin/<name>`.
    branches: Vec<String>,
}

fn read_repo(project: &str) -> Repo {
    let cwd = Path::new(project);
    let Ok(main) = worktree::layout::main_checkout(cwd) else {
        return Repo::default();
    };
    let branches = crate::git_cache::load(cwd)
        .map(|s| s.branches)
        .unwrap_or_default();
    let mut names: Vec<String> = branches
        .iter()
        .filter(|b| b.remote.is_none())
        .map(|b| b.name.clone())
        .collect();
    names.extend(
        branches
            .iter()
            .filter_map(|b| Some(format!("{}/{}", b.remote.as_ref()?, b.name)))
            .filter(|n| !n.ends_with("/HEAD")),
    );
    names.dedup();
    Repo {
        is_repo: true,
        base: worktree::base::detect_default(&main),
        branches: names,
    }
}

enum OpenMenu {
    Chat(Entity<Menu>),
    Base(Entity<SearchMenu>),
}

#[derive(Default)]
struct Anchors {
    project: AnchorSlot,
    chat: AnchorSlot,
    base: AnchorSlot,
}

pub(crate) struct StartDialog {
    seed: Seed,
    data_dir: Option<PathBuf>,
    projects: Vec<String>,
    chats: HashMap<String, Vec<OpenChat>>,
    existing: Option<(i64, Option<String>)>,
    pub(crate) project: String,
    /// The user chose the project; the bound one no longer replaces it.
    project_chosen: bool,
    prefs: StartPrefs,
    pub(crate) choices: StartChoices,
    pub(crate) chat: Option<i64>,
    /// The branch name last suggested; a field still showing it follows
    /// the loaded title.
    suggested: String,
    loaded: Option<Result<Loaded, String>>,
    repo: Option<Repo>,
    /// The shell is making the branch or worktree.
    pub(crate) busy: bool,
    /// Why the last start failed (a Git error, a plan error).
    pub(crate) error: Option<String>,
    pub(crate) name: Entity<Input>,
    menu: Option<(OpenMenu, Subscription)>,
    picker: Option<(Entity<ProjectPicker>, Subscription)>,
    anchors: Anchors,
    focus: FocusHandle,
    repo_task: Option<Task<()>>,
    _load: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DialogEvent> for StartDialog {}

impl Focusable for StartDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl StartDialog {
    pub(crate) fn new(setup: Setup, cx: &mut Context<Self>) -> Self {
        let Setup {
            seed,
            data_dir,
            projects,
            active,
            chats,
            existing,
        } = setup;
        let prefs = data_dir
            .as_deref()
            .map(StartPrefs::load)
            .unwrap_or_default();
        let card = seed.card.clone().unwrap_or_else(|| placeholder(&seed));
        let choices = StartChoices::prefill(&prefs, &card, None);
        let suggested = choices.branch_name.clone();
        let name = cx.new(|cx| {
            let mut input = Input::field("Branch name", "Feature/Name", content(0.35), cx);
            input.set_font_size(13.);
            input
        });
        name.update(cx, |input, cx| input.set_text(suggested.clone(), cx));
        let subscriptions = vec![
            cx.subscribe(&name, |this, input, _: &input::Changed, cx| {
                this.choices.branch_name = input.read(cx).content.to_string();
                this.error = None;
                cx.notify();
            }),
            cx.subscribe(&name, |this, _, _: &input::Submitted, cx| this.submit(cx)),
        ];
        let project = pick_project(None, seed.project.as_deref(), &active);
        let load_seed = seed.clone();
        let (dir, open) = (data_dir.clone(), projects.clone());
        let work = cx
            .background_executor()
            .spawn(async move { load(&load_seed, dir.as_deref(), &open) });
        let load_task = cx.spawn(async move |this, cx| {
            let loaded = work.await;
            let _ = this.update(cx, |this, cx| this.loaded(loaded, cx));
        });
        let mut this = Self {
            seed,
            data_dir,
            projects,
            chats,
            existing,
            project: String::new(),
            project_chosen: false,
            prefs,
            choices,
            chat: None,
            suggested,
            loaded: None,
            repo: None,
            busy: false,
            error: None,
            name,
            menu: None,
            picker: None,
            anchors: Anchors::default(),
            focus: cx.focus_handle(),
            repo_task: None,
            _load: load_task,
            _subscriptions: subscriptions,
        };
        this.set_project(project, cx);
        this
    }

    /// Where focus goes when the dialog opens: the branch name when it
    /// shows, else the dialog.
    pub(crate) fn initial_focus(&self, cx: &App) -> FocusHandle {
        if self.effective_choices().new_branch {
            self.name.read(cx).focus_handle(cx)
        } else {
            self.focus.clone()
        }
    }

    /// Where focus should return when it left the dialog (a menu closing
    /// behind it, the branch field going away); `None` while it is inside
    /// or a menu is open.
    pub(crate) fn lost_focus(&self, window: &Window, cx: &App) -> Option<FocusHandle> {
        if self.menu.is_some() || self.picker.is_some() {
            return None;
        }
        (!self.focus.contains_focused(window, cx)).then(|| self.initial_focus(cx))
    }

    fn loaded(&mut self, loaded: Result<Loaded, String>, cx: &mut Context<Self>) {
        if let Ok(loaded) = &loaded {
            if !self.project_chosen
                && let Some(project) = loaded.bound_project.clone()
                && project != self.project
            {
                self.set_project(project, cx);
            }
            // A field still showing the placeholder's suggestion follows the
            // card's real title.
            let current = self.name.read(cx).content.to_string();
            if self.seed.card.is_none() && current == self.suggested {
                let next = branch::suggest(&self.prefs.name_prefix, &loaded.card.title);
                self.suggested = next.clone();
                self.choices.branch_name = next.clone();
                self.name.update(cx, |input, cx| input.set_text(next, cx));
            }
        }
        self.loaded = Some(loaded);
        cx.notify();
    }

    /// Shows `project`'s chats and reads its repository.
    fn set_project(&mut self, project: String, cx: &mut Context<Self>) {
        self.project = project.clone();
        self.chat = self.open_chats().first().map(|c| c.id);
        self.repo = None;
        self.error = None;
        let work = cx
            .background_executor()
            .spawn(async move { read_repo(&project) });
        self.repo_task = Some(cx.spawn(async move |this, cx| {
            let repo = work.await;
            let _ = this.update(cx, |this, cx| {
                this.choices.base = repo.base.clone();
                this.repo = Some(repo);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn open_chats(&self) -> &[OpenChat] {
        self.chats.get(&self.project).map_or(&[], Vec::as_slice)
    }

    fn is_repo(&self) -> bool {
        self.repo.as_ref().is_none_or(|r| r.is_repo)
    }

    /// The card as loaded, else as seeded.
    fn card(&self) -> Option<&Card> {
        match &self.loaded {
            Some(Ok(loaded)) => Some(&loaded.card),
            _ => self.seed.card.as_ref(),
        }
    }

    /// The choices as they apply: no worktree without a new branch, no
    /// branch outside a repository.
    pub(crate) fn effective_choices(&self) -> StartChoices {
        let mut choices = self.choices.clone();
        if !self.is_repo() {
            choices.new_branch = false;
        }
        if !choices.new_branch {
            choices.worktree = false;
        }
        choices
    }

    /// The final branch name and whether Git takes it.
    pub(crate) fn preview(&self) -> (String, Result<(), String>) {
        self.choices.preview(&self.seed.item_id)
    }

    /// The plan, or why there is none yet (`None` while loading or busy).
    pub(crate) fn validate(&self) -> Result<StartPlan, Option<String>> {
        if self.busy {
            return Err(None);
        }
        let loaded = match &self.loaded {
            None => return Err(None),
            Some(Err(error)) => return Err(Some(error.clone())),
            Some(Ok(loaded)) => loaded,
        };
        if self.project.is_empty() {
            return Err(Some("Open a project to start work in.".into()));
        }
        let choices = self.effective_choices();
        if choices.chat == ChatTarget::OpenChat && self.chat.is_none() {
            return Err(Some("Choose the chat to add the card to.".into()));
        }
        let ctx = StartContext {
            card: &loaded.card,
            detail: &loaded.detail,
            sprint: self.seed.sprint.as_ref(),
            binding: loaded.binding.as_ref(),
            roles: &loaded.roles,
            schema: loaded.schema.as_ref(),
            me: loaded.me.as_deref(),
        };
        socode_core::integrations::start::plan(&ctx, &choices).map_err(Some)
    }

    #[cfg(test)]
    pub(crate) fn can_start(&self) -> bool {
        self.validate().is_ok()
    }

    pub(crate) fn submit(&mut self, cx: &mut Context<Self>) {
        let plan = match self.validate() {
            Ok(plan) => plan,
            Err(error) => {
                if error.is_some() {
                    self.error = error;
                }
                cx.notify();
                return;
            }
        };
        let (title, url) = match self.card() {
            Some(card) => (card.title.clone(), card.url.clone()),
            None => (self.seed.title.clone(), String::new()),
        };
        let chat = (plan.chat == ChatTarget::OpenChat)
            .then_some(self.chat)
            .flatten();
        self.error = None;
        cx.emit(DialogEvent::Start(Box::new(Launch {
            plan,
            project: self.project.clone(),
            chat,
            title,
            url,
            data_dir: self.data_dir.clone(),
            prefix: self.prefs.name_prefix.clone(),
        })));
        cx.notify();
    }

    /// The shell is making the branch or worktree.
    pub(crate) fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        cx.notify();
    }

    /// The branch or worktree could not be made: say why, keep the form.
    pub(crate) fn fail(&mut self, error: String, cx: &mut Context<Self>) {
        self.busy = false;
        self.error = Some(error);
        cx.notify();
    }

    pub(crate) fn set_chat_target(&mut self, target: ChatTarget, cx: &mut Context<Self>) {
        self.choices.chat = target;
        self.error = None;
        cx.notify();
    }

    fn open_chat_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items: Vec<MenuItem> = self
            .open_chats()
            .iter()
            .map(|chat| {
                MenuAction::new(chat.id.to_string(), chat.title.clone())
                    .icon("chat")
                    .checked(self.chat == Some(chat.id))
                    .into()
            })
            .collect();
        if items.is_empty() {
            return;
        }
        let menu = cx.new(|cx| Menu::new("Open chats", items, window, cx).width(360.));
        let events = cx.subscribe_in(&menu, window, |this, _, event: &MenuEvent, window, cx| {
            if let MenuEvent::Picked(id, _) = event {
                this.chat = id.parse().ok();
            }
            this.menu = None;
            window.focus(&this.focus, cx);
            cx.notify();
        });
        self.menu = Some((OpenMenu::Chat(menu), events));
        cx.notify();
    }

    fn open_base_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let branches = self
            .repo
            .as_ref()
            .map(|r| r.branches.clone())
            .unwrap_or_default();
        let current = self.choices.base.clone();
        let build: BuildItems = Rc::new(move |query: &str| {
            let query = query.trim().to_lowercase();
            branches
                .iter()
                .filter(|b| b.to_lowercase().contains(&query))
                .take(BRANCHES)
                .map(|b| {
                    MenuAction::new(b.clone(), b.clone())
                        .icon("git-branch")
                        .checked(current.as_deref() == Some(b.as_str()))
                        .into()
                })
                .collect()
        });
        let menu =
            cx.new(|cx| SearchMenu::new("Start from", "Search branches…", 320., build, window, cx));
        let events = cx.subscribe_in(&menu, window, |this, _, event: &MenuEvent, window, cx| {
            if let MenuEvent::Picked(id, _) = event {
                this.choices.base = Some(id.to_string());
            }
            this.menu = None;
            window.focus(&this.focus, cx);
            cx.notify();
        });
        self.menu = Some((OpenMenu::Base(menu), events));
        cx.notify();
    }

    fn open_project_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.new(|cx| ProjectPicker::new(&self.projects, &self.project, cx));
        let events = cx.subscribe_in(
            &picker,
            window,
            |this, _, picked: &ProjectPicked, window, cx| {
                this.picker = None;
                if let ProjectPicked::Project(path) = picked {
                    this.project_chosen = true;
                    if *path != this.project {
                        this.set_project(path.clone(), cx);
                    }
                }
                window.focus(&this.focus, cx);
                cx.notify();
            },
        );
        window.focus(&picker.read(cx).search_focus(cx), cx);
        self.picker = Some((picker, events));
        cx.notify();
    }
}

// ---------------------------------------------------------------------------
// Drawing.

fn caption(text: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(content(0.5))
        .child(text.into())
}

/// A labelled block of the form.
fn section(label: impl Into<SharedString>, body: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(caption(label))
        .child(body)
        .into_any_element()
}

/// The accent plate and its ink.
fn accent_plate() -> (gpui::Hsla, gpui::Hsla) {
    primary_action(true).unwrap_or_else(|| (accent_color(), white(1.)))
}

fn chip(text: impl Into<SharedString>, mono: bool) -> gpui::Div {
    div()
        .h(px(22.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(6.))
        .bg(content(0.06))
        .text_size(px(11.5))
        .text_color(content(0.75))
        .when(mono, |d| d.font_family(crate::fonts::mono()))
        .child(text.into())
}

fn skeleton(width: f32, height: f32) -> gpui::Div {
    div()
        .w(px(width))
        .h(px(height))
        .rounded(px(5.))
        .bg(content(0.07))
}

impl StartDialog {
    fn checkbox(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        on: bool,
        enabled: bool,
        cx: &mut Context<Self>,
        toggle: impl Fn(&mut Self) + 'static,
    ) -> AnyElement {
        let label = label.into();
        let (fill, ink) = accent_plate();
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .role(Role::CheckBox)
            .aria_label(label.clone())
            .aria_toggled(if on {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.5))
            .text_color(content(if on { 0.88 } else { 0.6 }))
            .when(!enabled, |d| d.opacity(0.4))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.text_color(content(0.95)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        toggle(this);
                        this.error = None;
                        cx.notify();
                    }))
            })
            .child(
                div()
                    .size(px(15.))
                    .flex_shrink_0()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(if on { fill } else { content(0.3) })
                    .when(on, |d| d.bg(fill))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(on, |d| d.child(icon("check", 10.).text_color(ink))),
            )
            .child(label)
            .into_any_element()
    }

    /// A 32px rounded trigger: icon, label, chevron.
    fn trigger(
        &self,
        id: &'static str,
        path: &'static str,
        label: impl Into<SharedString>,
        slot: &AnchorSlot,
        enabled: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let label = label.into();
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .role(Role::Button)
            .aria_label(label.clone())
            .relative()
            .h(px(32.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(content(0.12))
            .bg(content(0.04))
            .text_size(px(12.5))
            .text_color(content(0.85))
            .when(!enabled, |d| d.opacity(0.45))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(content(0.07)).border_color(content(0.18)))
            })
            .child(icon(path, 13.).text_color(content(0.5)))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .child(icon("chevron-down", 12.).text_color(content(0.45)))
            .child(slot.probe())
    }

    fn segment(
        &self,
        id: &'static str,
        label: &'static str,
        target: ChatTarget,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let on = self.choices.chat == target;
        let (fill, ink) = accent_plate();
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .role(Role::RadioButton)
            .aria_label(label)
            .aria_toggled(if on {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .flex_1()
            .h(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .text_size(px(12.5))
            .map(|d| {
                if on {
                    d.bg(fill)
                        .text_color(ink)
                        .font_weight(FontWeight::MEDIUM)
                        .shadow_sm()
                } else {
                    d.text_color(content(0.6))
                }
            })
            .when(!enabled, |d| d.opacity(0.4))
            .when(enabled && !on, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(content(0.06)).text_color(content(0.9)))
            })
            .when(enabled, |d| {
                d.on_click(cx.listener(move |this, _, _, cx| this.set_chat_target(target, cx)))
            })
            .child(label)
            .into_any_element()
    }

    fn banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (session, branch) = self.existing.clone()?;
        let text = match branch {
            Some(branch) => format!("Already started on {branch}"),
            None => "A chat already works on this card".into(),
        };
        let (fill, _) = accent_plate();
        Some(
            div()
                .debug_selector(|| "start-dialog-existing".into())
                .px(px(12.))
                .py(px(9.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(fill.opacity(0.3))
                .bg(fill.opacity(0.1))
                .child(icon("git-branch", 14.).text_color(fill))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(content(0.85))
                        .child(text),
                )
                .child(
                    crate::modal::ghost_button("start-dialog-continue", "Continue there")
                        .debug_selector(|| "start-dialog-continue".into())
                        .h(px(28.))
                        .px(px(10.))
                        .text_size(px(12.))
                        .cursor_pointer()
                        .on_click(
                            cx.listener(move |_, _, _, cx| cx.emit(DialogEvent::Continue(session))),
                        ),
                )
                .into_any_element(),
        )
    }

    fn header(&self) -> AnyElement {
        let card = self.card();
        let loading = self.loaded.is_none();
        let title = card
            .map(|c| c.title.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| self.seed.title.clone());
        let status = card.and_then(|c| c.status.clone());
        let sprint = (self.seed.sprint.as_ref().map(|s| s.name.clone()))
            .or_else(|| card.and_then(|c| c.sprint_name.clone()));
        let chips = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                chip(format!("#{}", self.seed.item_id), true)
                    .child(icon("inbox-monday", 11.).text_color(content(0.5))),
            )
            .map(|d| match (&status, loading && card.is_none()) {
                (Some(status), _) => d.child(
                    chip(status.label.clone(), false).child(
                        div()
                            .size(px(7.))
                            .rounded_full()
                            .bg(crate::monday_color::swatch(status.color.as_deref())),
                    ),
                ),
                (None, true) => d.child(skeleton(64., 22.)),
                (None, false) => d,
            })
            .child(div().flex_1())
            .when_some(sprint, |d, sprint| {
                d.child(
                    div()
                        .max_w(px(200.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_size(px(11.5))
                        .text_color(content(0.5))
                        .child(icon("kanban", 12.))
                        .child(div().truncate().child(sprint)),
                )
            });
        let title = if title.is_empty() {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(skeleton(360., 14.))
                .child(skeleton(220., 14.))
                .into_any_element()
        } else {
            div()
                .debug_selector(|| "start-dialog-title".into())
                .text_size(px(15.))
                .line_height(px(21.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(content(1.))
                .line_clamp(2)
                .child(title)
                .into_any_element()
        };
        div()
            .debug_selector(|| "start-dialog-card".into())
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(chips)
            .child(title)
            .when(matches!(&self.loaded, Some(Ok(l)) if l.offline), |d| {
                d.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(content(0.45))
                        .child("Offline: the chat gets the saved copy of the card."),
                )
            })
            .into_any_element()
    }

    fn project_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let label = if self.project.is_empty() {
            "Choose a project".to_owned()
        } else {
            crate::workspace::project_name(&self.project)
        };
        let trigger = self
            .trigger(
                "start-dialog-project",
                "folder",
                label,
                &self.anchors.project,
                !self.busy,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                if !this.busy {
                    this.open_project_picker(window, cx)
                }
            }));
        section("Project", trigger)
    }

    fn chat_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let chats = self.open_chats();
        let has_chats = !chats.is_empty();
        let segmented = div()
            .p(px(2.))
            .flex()
            .gap(px(2.))
            .rounded(px(8.))
            .bg(content(0.05))
            .child(self.segment(
                "start-dialog-new-chat",
                "New chat",
                ChatTarget::NewChat,
                !self.busy,
                cx,
            ))
            .child(self.segment(
                "start-dialog-open-chat",
                "Add to open chat",
                ChatTarget::OpenChat,
                !self.busy && has_chats,
                cx,
            ));
        let picked = (self.choices.chat == ChatTarget::OpenChat).then(|| {
            if !has_chats {
                return div()
                    .text_size(px(12.))
                    .text_color(content(0.45))
                    .child("This project has no open chats.")
                    .into_any_element();
            }
            let title = (self.chat)
                .and_then(|id| chats.iter().find(|c| c.id == id))
                .map(|c| c.title.clone())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "Choose a chat".into());
            self.trigger(
                "start-dialog-chat",
                "chat",
                title,
                &self.anchors.chat,
                !self.busy,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                if !this.busy {
                    this.open_chat_menu(window, cx)
                }
            }))
            .into_any_element()
        });
        section(
            "Chat",
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(segmented)
                .children(picked),
        )
    }

    fn branch_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let repo = self.is_repo();
        let enabled = !self.busy && repo;
        let choices = self.effective_choices();
        let base = (self.choices.base.clone())
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| {
                if self.repo.is_none() {
                    "…".into()
                } else {
                    "HEAD".into()
                }
            });
        let new_branch = self.checkbox(
            "start-dialog-new-branch",
            "Create a new branch from",
            choices.new_branch,
            enabled,
            cx,
            |this| this.choices.new_branch = !this.choices.new_branch,
        );
        let base_trigger = self
            .trigger(
                "start-dialog-base",
                "git-branch",
                base,
                &self.anchors.base,
                enabled && choices.new_branch && self.repo.is_some(),
            )
            .w(px(200.))
            .font_family(crate::fonts::mono())
            .on_click(cx.listener(|this, _, window, cx| {
                if !this.busy && this.choices.new_branch && this.repo.is_some() {
                    this.open_base_menu(window, cx)
                }
            }));
        let mut body = div().flex().flex_col().gap(px(10.)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .child(new_branch)
                .child(base_trigger),
        );
        if !repo {
            body =
                body.child(div().text_size(px(12.)).text_color(content(0.45)).child(
                    "This project is not a Git repository; the chat starts without a branch.",
                ));
        }
        if choices.new_branch {
            let (name, valid) = self.preview();
            let field = div()
                .debug_selector(|| "start-dialog-name".into())
                .h(px(32.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .border_1()
                .border_color(if valid.is_err() {
                    rgb(ERROR).into()
                } else {
                    content(0.12)
                })
                .bg(content(0.04))
                .when(self.busy, |d| d.opacity(0.5))
                .child(div().flex_1().min_w_0().child(self.name.clone()));
            let append = self.checkbox(
                "start-dialog-append-id",
                format!("Append the card's ID (#{})", self.seed.item_id),
                choices.append_id,
                !self.busy,
                cx,
                |this| this.choices.append_id = !this.choices.append_id,
            );
            let preview = div()
                .debug_selector(|| "start-dialog-preview".into())
                .px(px(10.))
                .py(px(7.))
                .rounded(px(8.))
                .bg(content(0.035))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(icon("git-branch", 12.).text_color(content(0.45)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(crate::fonts::mono())
                                .text_size(px(12.))
                                .text_color(content(if valid.is_ok() { 0.85 } else { 0.5 }))
                                .child(if name.is_empty() {
                                    "–".into()
                                } else {
                                    name.clone()
                                }),
                        ),
                )
                .when_some(valid.err(), |d, error| {
                    d.child(
                        div()
                            .debug_selector(|| "start-dialog-name-error".into())
                            .text_size(px(11.5))
                            .text_color(rgb(ERROR))
                            .child(error),
                    )
                });
            let worktree = self.checkbox(
                "start-dialog-worktree",
                "Use a separate worktree",
                choices.worktree,
                !self.busy,
                cx,
                |this| this.choices.worktree = !this.choices.worktree,
            );
            let folder = choices.worktree.then(|| {
                div()
                    .debug_selector(|| "start-dialog-folder".into())
                    .pl(px(23.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(11.5))
                    .text_color(content(0.5))
                    .child(icon("folder", 12.))
                    .child(
                        div()
                            .truncate()
                            .font_family(crate::fonts::mono())
                            .child(branch::worktree_folder(&name, &self.seed.item_id)),
                    )
            });
            body = body
                .child(field)
                .child(append)
                .child(preview)
                .child(worktree)
                .children(folder);
        }
        section("Branch", body)
    }

    fn monday_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let enabled = !self.busy;
        let c = &self.choices;
        section(
            format!("On {}", self.seed.provider.label()),
            div()
                .flex()
                .flex_col()
                .gap(px(9.))
                .child(self.checkbox(
                    "start-dialog-in-progress",
                    "Move to In progress",
                    c.move_in_progress,
                    enabled,
                    cx,
                    |this| this.choices.move_in_progress = !this.choices.move_in_progress,
                ))
                .child(self.checkbox(
                    "start-dialog-assign",
                    "Assign me",
                    c.assign_me,
                    enabled,
                    cx,
                    |this| this.choices.assign_me = !this.choices.assign_me,
                ))
                .child(self.checkbox(
                    "start-dialog-update",
                    "Post a \"work started\" update",
                    c.post_update,
                    enabled,
                    cx,
                    |this| this.choices.post_update = !this.choices.post_update,
                )),
        )
    }

    fn popovers(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if let Some((menu, _)) = &self.menu {
            out.push(match menu {
                OpenMenu::Chat(menu) => {
                    menu_popover(menu, Anchor::Slot(self.anchors.chat.clone()), cx)
                        .into_any_element()
                }
                OpenMenu::Base(menu) => menu
                    .read(cx)
                    .popover(Anchor::Slot(self.anchors.base.clone()), cx)
                    .into_any_element(),
            });
        }
        if let Some((picker, _)) = &self.picker {
            let weak = cx.weak_entity();
            out.push(
                popover(
                    "start-dialog-project-picker",
                    Anchor::Slot(self.anchors.project.clone()),
                )
                .width(320.)
                .on_dismiss(move |_, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.picker = None;
                        cx.notify();
                    });
                })
                .child(picker.clone())
                .into_any_element(),
            );
        }
        out
    }
}

impl gpui::Render for StartDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.name
            .update(cx, |input, _| input.set_read_only(self.busy));
        let plan = self.validate();
        let valid = plan.is_ok();
        let problem = self.error.clone().or_else(|| {
            // A branch name error shows under the preview already.
            let branch_error = self.effective_choices().new_branch && self.preview().1.is_err();
            match &plan {
                Err(Some(error)) if !branch_error => Some(error.clone()),
                _ => None,
            }
        });
        let (fill, ink) = accent_plate();
        let start_label = if self.busy { "Starting…" } else { "Start" };
        let start = div()
            .id("start-dialog-start")
            .debug_selector(|| "start-dialog-start".into())
            .role(Role::Button)
            .aria_label(start_label)
            .h(px(32.))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(8.))
            .bg(fill)
            .text_color(ink)
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .when(!valid, |d| d.opacity(0.4))
            .when(valid, |d| {
                d.cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .on_click(cx.listener(|this, _, _, cx| this.submit(cx)))
            })
            .child(icon(if self.busy { "loader" } else { "play" }, 12.).text_color(ink))
            .child(start_label);
        let card = crate::modal::card().w(px(WIDTH)).child(
            crate::modal::card_body()
                .gap(px(18.))
                .children(self.banner(cx))
                .child(self.header())
                .child(div().h(px(1.)).bg(content(0.07)))
                .child(self.project_section(cx))
                .child(self.chat_section(cx))
                .child(self.branch_section(cx))
                .child(self.monday_section(cx))
                .when_some(problem, |d, problem| {
                    d.child(
                        div()
                            .id("start-dialog-error")
                            .debug_selector(|| "start-dialog-error".into())
                            .role(Role::Alert)
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(px(8.))
                            .bg(gpui::Hsla::from(rgb(ERROR)).opacity(0.1))
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(rgb(ERROR))
                            .child(problem),
                    )
                })
                .child(
                    crate::modal::actions()
                        .mt(px(2.))
                        .child(
                            crate::modal::ghost_button("start-dialog-cancel", "Cancel")
                                .debug_selector(|| "start-dialog-cancel".into())
                                .cursor_pointer()
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(DialogEvent::Cancel))),
                        )
                        .child(start),
                ),
        );
        let entity = cx.weak_entity();
        let _ = window;
        div()
            .id("start-dialog")
            .debug_selector(|| "start-dialog".into())
            .role(Role::Dialog)
            .aria_label("Start work on the card")
            .absolute()
            .inset_0()
            .track_focus(&self.focus)
            .key_context("StartCardDialog")
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" if this.menu.is_none() && this.picker.is_none() => {
                        cx.stop_propagation();
                        cx.emit(DialogEvent::Cancel);
                    }
                    // The branch field submits on its own.
                    "enter"
                        if this.menu.is_none()
                            && this.picker.is_none()
                            && !this.name.read(cx).focus_handle(cx).is_focused(window) =>
                    {
                        cx.stop_propagation();
                        this.submit(cx);
                    }
                    _ => {}
                }
            }))
            .on_action(cx.listener(|this, _: &crate::popover::Cancel, _, cx| {
                cx.stop_propagation();
                if this.menu.is_none() && this.picker.is_none() {
                    cx.emit(DialogEvent::Cancel);
                }
            }))
            // The Shell binds Escape to DismissMenu, which would close what is behind.
            .on_action(cx.listener(|this, _: &crate::shell::DismissMenu, _, cx| {
                cx.stop_propagation();
                if this.menu.is_none() && this.picker.is_none() {
                    cx.emit(DialogEvent::Cancel);
                }
            }))
            .child(crate::modal::overlay("start-dialog", card, move |_, cx| {
                let _ = entity.update(cx, |this, cx| {
                    if !this.busy {
                        cx.emit(DialogEvent::Cancel)
                    }
                });
            }))
            .children(self.popovers(cx))
    }
}

#[cfg(test)]
#[path = "start_dialog_tests.rs"]
pub(crate) mod tests;
