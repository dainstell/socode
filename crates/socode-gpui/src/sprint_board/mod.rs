//! Sprint mode's board (docs/native/sprint-board.md): the project's
//! monday.com sprint as a kanban of status lanes, with a header for the
//! sprint and its progress, filters, a backlog panel and a card drawer.
//!
//! This module holds the state and the loading. Data comes from
//! `integrations::sprint::load` on the background executor: first from the
//! cache alone (shown at once), then from monday.com. A generation counter
//! drops answers that a newer request outran; the board refreshes every
//! minute while on screen and every five minutes off it (through the
//! cache's freshness rules, so free plans last the day), and ⌘R asks
//! monday.com at once. Edits are optimistic: the board changes first and
//! goes back, with a note, when monday.com refuses.
//!
//! Drawing lives in the sibling modules: `header` (board, sprint, summary,
//! toolbar), `lanes` (columns, swimlanes, drag and drop), `card`, `detail`
//! (the drawer, a hosted `card_detail::CardDetail`), `backlog`, `menus` and
//! `empty` (states without a board).
mod backlog;
mod card;
pub(crate) mod card_detail;
mod detail;
mod empty;
mod header;
mod lanes;
mod menus;
pub(crate) mod model;
pub(crate) mod my_sprint;
pub(crate) mod send_to_kanban;
pub(crate) mod start_dialog;
#[cfg(test)]
pub(crate) mod tests;

use crate::{
    input::{self, Input},
    popover::AnchorSlot,
    theme::*,
};
use chrono::NaiveDate;
use gpui::{
    Animation, AnimationExt, AnyElement, App, Context, EventEmitter, FocusHandle, Focusable,
    FontWeight, KeyBinding, Subscription, Task, Window, actions, div, prelude::*, px,
};
use socode_core::integrations::{
    self as integrations, Account, BoardSchema, Cache, Container, Provider, StatusCell, StatusKey,
    TrackerBinding, TrackerError,
    sprint::{self, Card, Sprint, SprintTracker, SprintView},
    start::CardLinks,
    views::BoardView,
    writeback,
};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::PathBuf,
    time::{Duration, Instant},
};

pub(crate) use model::SprintPrefs;
use model::{Filters, LaneLayout, PickedBoard};

actions!(
    sprint_board,
    [Refresh, Find, Left, Right, Up, Down, OpenCard, Clear]
);

const CONTEXT: &str = "SprintBoard";
/// Polls look this often; a refresh happens when the last one is older
/// than the interval for being on or off screen.
const POLL: Duration = Duration::from_secs(30);
const ON_SCREEN: Duration = Duration::from_secs(60);
const OFF_SCREEN: Duration = Duration::from_secs(300);
const TOAST: Duration = Duration::from_secs(6);

pub(crate) fn bind(cx: &mut App) {
    let m = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    let c = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new(&format!("{m}-r"), Refresh, c),
        KeyBinding::new(&format!("{m}-f"), Find, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new("up", Up, c),
        KeyBinding::new("down", Down, c),
        KeyBinding::new("enter", OpenCard, c),
        KeyBinding::new("escape", Clear, c),
    ]);
}

pub(crate) enum Event {
    /// Start work on a card, or continue it when a chat already works on
    /// it. The shell opens the Start dialog (chat, branch, worktree).
    StartCard { item_id: String, board_id: String },
    /// Open Settings → Integrations to connect monday.com.
    OpenIntegrations,
    /// The saved choices changed; the shell keeps them in the workspace.
    PrefsChanged(SprintPrefs),
}

/// A note at the bottom of the board that leaves by itself.
pub(super) struct Toast {
    pub text: String,
    id: u64,
}

/// The fields the board owns.
pub(super) struct Inputs {
    pub search: gpui::Entity<Input>,
    pub board_query: gpui::Entity<Input>,
    /// A new card's title, in the lane it is added to.
    pub new_card: gpui::Entity<Input>,
}

/// How to put things back when monday.com refuses an edit.
pub(super) enum Undo {
    Move(model::Moved),
    Card(Card),
    ToBacklog(model::Moved),
    FromBacklog { card: Card, index: usize },
}

/// The board's monday views and which items each keeps.
#[derive(Clone, Debug, Default)]
pub(super) struct Views {
    pub list: Vec<BoardView>,
    /// View id → the ids of the items it keeps.
    pub keeps: HashMap<String, HashSet<String>>,
    /// Views with rules the board cannot apply.
    pub partial: HashSet<String>,
}

impl Views {
    fn of(snapshot: &socode_core::integrations::BoardSnapshot, me: Option<&str>) -> Self {
        let schema = &snapshot.schema;
        let list = schema.views.clone().unwrap_or_default();
        let keeps = list
            .iter()
            .filter(|v| !v.filter.is_empty())
            .map(|v| {
                let ids = (snapshot.items.iter())
                    .filter(|item| v.filter.matches(item, schema, me))
                    .map(|item| item.id.clone())
                    .collect();
                (v.id.clone(), ids)
            })
            .collect();
        let partial = (list.iter())
            .filter(|v| v.filter.partial(schema))
            .map(|v| v.id.clone())
            .collect();
        Self {
            list,
            keeps,
            partial,
        }
    }
}

pub(crate) struct SprintBoardView {
    focus: FocusHandle,
    data_dir: Option<PathBuf>,
    project: Option<PathBuf>,
    prefs: SprintPrefs,
    /// The tracker the board comes from.
    provider: Provider,
    /// The lane (its title) a card is being added to, and whether the
    /// tracker is making it.
    pub(super) adding: Option<String>,
    pub(super) creating: bool,
    /// Cards made here, kept on the board until the tracker lists them
    /// (trackers may list a new card a while later), for two minutes at most.
    made: Vec<(Card, std::time::Instant)>,
    /// The project's binding, or one made from the picked board.
    binding: Option<TrackerBinding>,
    /// The binding comes from the project's settings file.
    bound: bool,
    /// A fetch has said whether there is a binding.
    resolved: bool,
    account: Option<Account>,
    connected: Option<bool>,
    data: Option<SprintView>,
    /// The cards' board schema (priority labels, the board's address).
    schema: Option<BoardSchema>,
    /// The source has no sprints.
    no_sprints: bool,
    /// The sprint picked; `None` is the active one.
    sprint: Option<String>,
    loading: bool,
    error: Option<String>,
    boards: Option<Vec<Container>>,
    boards_error: Option<String>,
    backlog: Option<Vec<Card>>,
    backlog_error: Option<String>,
    links: CardLinks,
    /// A board shown instead of the project's (a monday note's), until
    /// "Change board" or another project.
    focus_board: Option<PickedBoard>,
    /// A card to select once the board shows it ("Show on Sprint board").
    reveal: Option<String>,
    filters: Filters,
    /// Lane titles folded to a strip.
    collapsed: BTreeSet<String>,
    views: Views,
    /// The monday view shown; `None` is "All".
    view: Option<String>,
    /// The board key the default view was chosen for.
    view_key: Option<String>,
    /// A lane header being dragged: its title and the shown place it would
    /// take.
    lane_drag: Option<(String, Option<usize>)>,
    selected: Option<String>,
    hovered: Option<String>,
    detail: Option<detail::Detail>,
    menu: Option<menus::Open>,
    drag: lanes::Drag,
    /// Each card's bounds, for drop places and menus.
    slots: HashMap<String, AnchorSlot>,
    anchors: menus::Anchors,
    toast: Option<Toast>,
    inputs: Inputs,
    pub(crate) visible: bool,
    last_refresh: Option<Instant>,
    generation: u64,
    toast_id: u64,
    /// Edits monday.com has not answered yet; a fetch that lands meanwhile
    /// keeps the board as edited.
    pending: usize,
    fetch: Option<Task<()>>,
    cache_fetch: Option<Task<()>>,
    _poll: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Event> for SprintBoardView {}

impl Focusable for SprintBoardView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn field(label: &str, placeholder: &str, size: f32, cx: &mut App) -> gpui::Entity<Input> {
    let (label, placeholder) = (label.to_owned(), placeholder.to_owned());
    cx.new(|cx| {
        let mut input = Input::field(label, placeholder, content(0.38), cx);
        input.set_font_size(size);
        input
    })
}

impl SprintBoardView {
    pub(crate) fn new(prefs: SprintPrefs, cx: &mut Context<Self>) -> Self {
        let inputs = Inputs {
            search: field("Search cards", "Search cards or IDs…", 12., cx),
            board_query: field("Find board", "Find a board…", 13., cx),
            new_card: field("New card", "Card title, then ↩", 13., cx),
        };
        let subscriptions = vec![
            cx.subscribe(&inputs.search, |this, input, _: &input::Changed, cx| {
                this.filters.query = input.read(cx).content.to_string();
                cx.notify();
            }),
            cx.subscribe(&inputs.board_query, |_, _, _: &input::Changed, cx| {
                cx.notify()
            }),
            cx.subscribe(&inputs.new_card, |this, _, _: &input::Submitted, cx| {
                this.create_card(cx)
            }),
        ];
        let poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                let alive = this.update(cx, |this, cx| {
                    let interval = if this.visible { ON_SCREEN } else { OFF_SCREEN };
                    let due = this.last_refresh.is_some_and(|at| at.elapsed() >= interval);
                    if due && !this.loading && this.pending == 0 {
                        this.reload(false, cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        Self {
            focus: cx.focus_handle(),
            data_dir: None,
            project: None,
            prefs,
            provider: FALLBACK_PROVIDER,
            adding: None,
            creating: false,
            made: Vec::new(),
            binding: None,
            bound: false,
            resolved: false,
            account: None,
            connected: None,
            data: None,
            schema: None,
            no_sprints: false,
            sprint: None,
            loading: false,
            error: None,
            boards: None,
            boards_error: None,
            backlog: None,
            backlog_error: None,
            links: CardLinks::default(),
            focus_board: None,
            reveal: None,
            filters: Filters::default(),
            collapsed: BTreeSet::new(),
            views: Views::default(),
            view: None,
            view_key: None,
            lane_drag: None,
            selected: None,
            hovered: None,
            detail: None,
            menu: None,
            drag: lanes::Drag::default(),
            slots: HashMap::new(),
            anchors: menus::Anchors::default(),
            toast: None,
            inputs,
            visible: false,
            last_refresh: None,
            generation: 0,
            toast_id: 0,
            pending: 0,
            fetch: None,
            cache_fetch: None,
            _poll: poll,
            _subscriptions: subscriptions,
        }
    }

    /// Shows the board of `project`, keeping cards in `data_dir`'s cache
    /// (without one, the folder it has). The same project again changes
    /// nothing.
    pub(crate) fn set_context(
        &mut self,
        data_dir: Option<PathBuf>,
        project: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let data_dir = data_dir.or_else(|| self.data_dir.clone());
        if self.data_dir == data_dir && self.project == project {
            return;
        }
        if self.project != project {
            self.focus_board = None;
        }
        self.data_dir = data_dir;
        self.project = project;
        self.reset(cx);
        self.load(cx);
    }

    /// Whether the board is on screen. Coming back after a while refreshes it.
    pub(crate) fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if !visible {
            self.menu = None;
            self.drag = lanes::Drag::default();
        } else if self
            .last_refresh
            .is_some_and(|at| at.elapsed() >= ON_SCREEN)
            && !self.loading
        {
            self.reload(false, cx);
        }
        cx.notify();
    }

    /// Forgets what was shown for the last project or sprint source.
    fn reset(&mut self, cx: &mut Context<Self>) {
        self.binding = None;
        self.bound = false;
        self.resolved = false;
        self.data = None;
        self.schema = None;
        self.no_sprints = false;
        self.sprint = None;
        self.error = None;
        self.boards_error = None;
        self.backlog = None;
        self.backlog_error = None;
        self.selected = None;
        self.detail = None;
        self.menu = None;
        self.drag = lanes::Drag::default();
        self.filters.people.clear();
        self.filters.priorities.clear();
        self.filters.kinds.clear();
        self.views = Views::default();
        self.view = None;
        self.view_key = None;
        self.lane_drag = None;
        cx.notify();
    }

    /// The cached copy at once, then monday.com.
    pub(super) fn load(&mut self, cx: &mut Context<Self>) {
        self.reload(false, cx);
        self.load_cached(cx);
    }

    fn picked(&self) -> Option<PickedBoard> {
        let project = self.project.as_ref()?.to_string_lossy().into_owned();
        self.prefs.boards.get(&project).cloned()
    }

    fn request(&self, dir: PathBuf, refresh: bool, live: bool) -> Request {
        Request {
            dir,
            project: self.project.clone(),
            picked: self.picked(),
            focus: self.focus_board.clone(),
            sprint: self.sprint.clone(),
            refresh,
            live,
            backlog: self.prefs.backlog,
            boards: true,
            today: today(),
        }
    }

    /// Asks monday.com (through the cache; `refresh` skips its freshness).
    pub(super) fn reload(&mut self, refresh: bool, cx: &mut Context<Self>) {
        let Some(dir) = self.data_dir.clone() else {
            return;
        };
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.loading = true;
        self.last_refresh = Some(Instant::now());
        let request = self.request(dir, refresh, true);
        let work = cx
            .background_executor()
            .spawn(async move { fetch(request) });
        self.fetch = Some(cx.spawn(async move |this, cx| {
            let loaded = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.loading = false;
                this.apply(loaded, true, cx);
            });
        }));
        cx.notify();
    }

    /// The cache alone, shown while monday.com has not answered.
    fn load_cached(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.data_dir.clone() else {
            return;
        };
        let generation = self.generation;
        let request = self.request(dir, false, false);
        let work = cx
            .background_executor()
            .spawn(async move { fetch(request) });
        self.cache_fetch = Some(cx.spawn(async move |this, cx| {
            let loaded = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.generation == generation && this.loading {
                    this.apply(loaded, false, cx);
                }
            });
        }));
    }

    fn apply(&mut self, loaded: Loaded, live: bool, cx: &mut Context<Self>) {
        self.provider = loaded.provider;
        self.binding = loaded.binding;
        self.bound = loaded.bound;
        self.resolved = true;
        self.links = loaded.links;
        if loaded.account.is_some() {
            self.account = loaded.account;
        }
        if live {
            self.connected = loaded.connected;
        }
        if let Some(boards) = loaded.boards {
            match boards {
                Ok(boards) => {
                    self.boards = Some(boards);
                    self.boards_error = None;
                }
                Err(error) if live => self.boards_error = Some(error),
                Err(_) => {}
            }
        }
        if loaded.schema.is_some() {
            self.schema = loaded.schema;
        }
        if let Some(views) = loaded.views {
            self.views = views;
        }
        let offline = self.connected == Some(false);
        match loaded.view {
            None => {
                self.data = None;
                self.no_sprints = false;
            }
            Some(Ok(Some(view))) => {
                self.no_sprints = false;
                if live && !offline {
                    self.error = None;
                }
                match &mut self.data {
                    // An edit in flight keeps its board; the sprints may change.
                    Some(data) if self.pending > 0 => data.sprints = view.sprints,
                    _ => self.data = Some(view),
                }
                self.keep_made();
            }
            Some(Ok(None)) if live || self.data.is_none() => {
                self.data = None;
                self.no_sprints = true;
            }
            Some(Ok(None)) => {}
            Some(Err(error)) => {
                if live && !offline {
                    self.error = Some(error.to_string());
                }
            }
        }
        if let Some(backlog) = loaded.backlog {
            match backlog {
                Ok(cards) if self.pending == 0 => {
                    self.backlog = Some(cards);
                    self.backlog_error = None;
                }
                Ok(_) => {}
                Err(error) if live && !offline => self.backlog_error = Some(error),
                Err(_) => {}
            }
        }
        self.drop_stale_selection();
        self.settle_view();
        self.apply_reveal(live, cx);
        cx.notify();
    }

    /// The key board choices are saved under: the binding's board, which
    /// stays when one board per sprint changes the board shown.
    pub(super) fn board_key(&self) -> Option<String> {
        (self.binding.as_ref())
            .map(|b| b.board.clone())
            .filter(|b| !b.is_empty())
            .or_else(|| self.data.as_ref().map(|d| d.board.board_id.clone()))
    }

    /// The lanes' saved arrangement on this board.
    pub(super) fn layout(&self) -> LaneLayout {
        (self.board_key())
            .and_then(|key| self.prefs.lanes.get(&key).cloned())
            .unwrap_or_default()
    }

    /// The lanes shown, by index into `board.lanes`, in the order shown.
    pub(super) fn shown_lanes(&self) -> Vec<usize> {
        match self.data.as_ref() {
            Some(data) => self.layout().shown(&data.board.lanes),
            None => Vec::new(),
        }
    }

    /// Saves a changed lane arrangement (an empty one is monday's order).
    pub(super) fn set_layout(&mut self, layout: LaneLayout, cx: &mut Context<Self>) {
        let Some(key) = self.board_key() else {
            return;
        };
        let mut prefs = self.prefs.clone();
        if layout.is_empty() {
            prefs.lanes.remove(&key);
        } else {
            prefs.lanes.insert(key, layout);
        }
        self.set_prefs(prefs, cx);
    }

    /// Whether `card` shows: the toolbar's filters and the monday view.
    pub(super) fn keeps(&self, card: &Card) -> bool {
        self.filters.matches(card, self.me())
            && self.view.as_ref().is_none_or(|view| {
                self.views
                    .keeps
                    .get(view)
                    .is_none_or(|ids| ids.contains(&card.id))
            })
    }

    /// Opens the pinned view the first time a board shows, and falls back
    /// to "All" when the shown view is gone.
    fn settle_view(&mut self) {
        let key = self.board_key();
        let known = (self.schema.as_ref()).is_some_and(|s| s.views.is_some());
        if self.data.is_some() && key.is_some() && self.view_key != key && known {
            let pin = key.as_ref().and_then(|k| self.prefs.pinned_views.get(k));
            self.view = model::default_view(&self.views.list, pin).map(|v| v.id.clone());
            self.view_key = key;
        } else if let Some(view) = self.view.as_ref()
            && !self.views.list.iter().any(|v| &v.id == view)
            && known
        {
            self.view = None;
        }
    }

    /// Shows monday view `id` (`None`: All).
    pub(super) fn choose_view(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.menu = None;
        self.view = id;
        self.drop_stale_selection();
        cx.notify();
    }

    /// Pins view `id` as the board's default, or unpins it.
    pub(super) fn toggle_pin(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(key) = self.board_key() else {
            return;
        };
        let Some(view) = self.views.list.iter().find(|v| v.id == id).cloned() else {
            return;
        };
        let mut prefs = self.prefs.clone();
        if self.pinned_view().as_deref() == Some(id) {
            prefs.pinned_views.remove(&key);
        } else {
            prefs.pinned_views.insert(
                key,
                model::PinnedView {
                    id: view.id,
                    name: view.name,
                },
            );
        }
        self.menu = None;
        self.set_prefs(prefs, cx);
    }

    /// The id of the view pinned on this board, if it is one of its views.
    pub(super) fn pinned_view(&self) -> Option<String> {
        let key = self.board_key()?;
        let pin = self.prefs.pinned_views.get(&key);
        model::default_view(&self.views.list, pin).map(|v| v.id.clone())
    }

    #[cfg(test)]
    pub(crate) fn shown_view(&self) -> Option<&str> {
        self.view.as_deref()
    }

    /// Selects the card "Show on Sprint board" asked for once the board
    /// has it; a live answer without it says so.
    fn apply_reveal(&mut self, live: bool, cx: &mut Context<Self>) {
        let Some(id) = self.reveal.clone() else {
            return;
        };
        if self.card(&id).is_some() {
            self.reveal = None;
            self.selected = Some(id);
        } else if live && !self.loading {
            self.reveal = None;
            self.toast("This card is not on the sprint shown here.".into(), cx);
        }
    }

    fn drop_stale_selection(&mut self) {
        let known = |id: &String| {
            self.data
                .as_ref()
                .is_some_and(|d| d.board.card(id).is_some())
                || self
                    .backlog
                    .as_ref()
                    .is_some_and(|b| b.iter().any(|c| &c.id == id))
        };
        if self.selected.as_ref().is_some_and(|id| !known(id)) {
            self.selected = None;
        }
    }

    pub(super) fn set_prefs(&mut self, prefs: SprintPrefs, cx: &mut Context<Self>) {
        if self.prefs != prefs {
            self.prefs = prefs.clone();
            cx.emit(Event::PrefsChanged(prefs));
        }
        cx.notify();
    }

    /// Shows sprint `id` (from the switcher or the rail).
    pub(crate) fn choose_sprint(&mut self, id: String, cx: &mut Context<Self>) {
        self.menu = None;
        if self.current_sprint_id().as_deref() == Some(id.as_str()) {
            cx.notify();
            return;
        }
        self.sprint = Some(id);
        self.selected = None;
        self.detail = None;
        self.load(cx);
    }

    pub(super) fn current_sprint_id(&self) -> Option<String> {
        let data = self.data.as_ref()?;
        data.board.sprint.as_ref().map(|s| s.id.clone())
    }

    /// Keeps `id` as the board of a project without a binding.
    pub(super) fn pick_board(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        let Some(project) = self.project.as_ref() else {
            return;
        };
        let mut prefs = self.prefs.clone();
        prefs.boards.insert(
            project.to_string_lossy().into_owned(),
            PickedBoard { id, name },
        );
        self.set_prefs(prefs, cx);
        self.reset(cx);
        self.load(cx);
    }

    /// Lets go of the picked board, back to the picker.
    pub(super) fn change_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.as_ref() else {
            return;
        };
        let mut prefs = self.prefs.clone();
        prefs.boards.remove(project.to_string_lossy().as_ref());
        self.focus_board = None;
        self.set_prefs(prefs, cx);
        self.reset(cx);
        self.inputs
            .board_query
            .update(cx, |input, cx| input.set_text(String::new(), cx));
        window.focus(&self.inputs.board_query.focus_handle(cx), cx);
        self.load(cx);
    }

    pub(super) fn toggle_backlog(&mut self, cx: &mut Context<Self>) {
        let mut prefs = self.prefs.clone();
        prefs.backlog = !prefs.backlog;
        let open = prefs.backlog;
        self.set_prefs(prefs, cx);
        if open && self.backlog.is_none() {
            self.load(cx);
        }
    }

    pub(super) fn set_swimlane(&mut self, swimlane: model::Swimlane, cx: &mut Context<Self>) {
        let mut prefs = self.prefs.clone();
        prefs.swimlane = swimlane;
        self.menu = None;
        self.set_prefs(prefs, cx);
    }

    /// Shows board `id` (a monday note's) instead of the project's, with
    /// "Only mine" as the note had "assigned to me".
    pub(crate) fn show_board(
        &mut self,
        id: String,
        name: String,
        mine: bool,
        cx: &mut Context<Self>,
    ) {
        let focus = PickedBoard { id, name };
        self.filters.mine = mine;
        if self.focus_board.as_ref() == Some(&focus) {
            cx.notify();
            return;
        }
        self.focus_board = Some(focus);
        self.reset(cx);
        self.load(cx);
    }

    /// The board shown instead of the project's, if any.
    #[cfg(test)]
    pub(crate) fn focus_board(&self) -> Option<&PickedBoard> {
        self.focus_board.as_ref()
    }

    /// Selects card `id` once the board shows it.
    pub(crate) fn reveal_card(&mut self, id: String, cx: &mut Context<Self>) {
        self.reveal = Some(id);
        self.detail = None;
        self.apply_reveal(false, cx);
        cx.notify();
    }

    /// Card `id` and the sprint shown, for the Start dialog.
    pub(crate) fn start_seed(&self, id: &str) -> Option<(Card, Option<Sprint>)> {
        let card = self.card(id)?.clone();
        let sprint = (self.data.as_ref()).and_then(|d| d.board.sprint.clone());
        Some((card, sprint))
    }

    pub(crate) fn data_dir(&self) -> Option<PathBuf> {
        self.data_dir.clone()
    }

    /// Asks monday.com at once (⌘R, "Sprint: Refresh").
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.reload(true, cx);
    }

    /// Reads the card links again (a start recorded one) and refreshes.
    pub(crate) fn refresh_links(&mut self, cx: &mut Context<Self>) {
        if !self.loading {
            self.reload(false, cx);
        }
    }

    #[cfg(test)]
    pub(crate) fn selected_card(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn only_mine(&self) -> bool {
        self.filters.mine
    }

    /// The signed-in user's monday id.
    pub(super) fn me(&self) -> Option<&str> {
        self.account.as_ref().map(|a| a.id.as_str())
    }

    pub(super) fn card(&self, id: &str) -> Option<&Card> {
        let data = self.data.as_ref()?;
        data.board.card(id).or_else(|| {
            self.backlog
                .as_ref()
                .and_then(|b| b.iter().find(|c| c.id == id))
        })
    }

    pub(super) fn linked(&self, id: &str) -> bool {
        !self.links.links(id).is_empty()
    }

    /// The board's address in its tracker.
    pub(super) fn board_url(&self) -> Option<String> {
        let data = self.data.as_ref()?;
        let id = &data.board.board_id;
        if let Some(url) = (self.schema.as_ref())
            .filter(|s| &s.id == id)
            .and_then(|s| s.url.clone())
            .filter(|u| !u.is_empty())
        {
            return Some(url);
        }
        let slug = self.account.as_ref().map(|a| a.slug.as_str())?;
        self.provider.board_url(slug, id)
    }

    pub(super) fn board_name(&self) -> String {
        let schema_name = (self.schema.as_ref()).map(|s| s.name.clone());
        let binding_name = (self.binding.as_ref())
            .map(|b| b.board_name.clone())
            .filter(|n| !n.is_empty());
        binding_name
            .or(schema_name)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Sprint board".into())
    }

    pub(super) fn toast(&mut self, text: String, cx: &mut Context<Self>) {
        self.toast_id += 1;
        let id = self.toast_id;
        self.toast = Some(Toast { text, id });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TOAST).await;
            let _ = this.update(cx, |this, cx| {
                if this.toast.as_ref().is_some_and(|t| t.id == id) {
                    this.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Runs `op` against the tracker after the board already shows its
    /// result; on failure `undo` puts the board back and a note says why.
    pub(super) fn write(
        &mut self,
        what: &'static str,
        undo: Undo,
        op: impl FnOnce(&dyn SprintTracker, &Cache) -> Result<(), TrackerError> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(dir) = self.data_dir.clone() else {
            self.undo(undo);
            return;
        };
        self.pending += 1;
        let provider = self.provider;
        let project = self.project.clone();
        let work = cx.background_executor().spawn(async move {
            let client = live_client(provider, project.as_deref())?;
            op(client.as_ref(), &Cache::new(&dir, provider))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.pending -= 1;
                match result {
                    Ok(()) if this.pending == 0 => this.reload(true, cx),
                    Ok(()) => {}
                    Err(error) => {
                        this.undo(undo);
                        this.toast(format!("{what} failed. {error}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// "+" on lane `lane`: a title field at the lane's top.
    pub(super) fn start_adding(
        &mut self,
        lane: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.is_none() {
            return;
        }
        self.adding = Some(lane);
        self.inputs
            .new_card
            .update(cx, |input, cx| input.set_text(String::new(), cx));
        window.focus(&self.inputs.new_card.focus_handle(cx), cx);
        cx.notify();
    }

    /// Makes the typed card in the sprint on screen, with the lane's status
    /// (the "No status" lane sets none), then reads the board again.
    pub(super) fn create_card(&mut self, cx: &mut Context<Self>) {
        let title = self.inputs.new_card.read(cx).content.trim().to_owned();
        let (Some(lane), Some(data), Some(dir)) = (
            self.adding.clone(),
            self.data.as_ref(),
            self.data_dir.clone(),
        ) else {
            return;
        };
        if title.is_empty() || self.creating {
            return;
        }
        let label = (data.board.lanes.iter())
            .find(|l| l.title() == lane)
            .and_then(|l| l.label.clone());
        let column = data.board.status_column.clone();
        let made_status = column
            .clone()
            .zip(label.clone())
            .map(|(column, label)| StatusCell {
                column,
                label,
                color: None,
            });
        let made_title = title.clone();
        let source = data.source.clone();
        let sprint = data.board.sprint.clone();
        let board = data.board.board_id.clone();
        let (provider, project) = (self.provider, self.project.clone());
        self.creating = true;
        let work = cx.background_executor().spawn(async move {
            let client = live_client(provider, project.as_deref())?;
            let status = column.as_deref().zip(label.as_deref());
            sprint::create_card(
                client.as_ref(),
                &Cache::new(&dir, provider),
                &source,
                sprint.as_ref(),
                &title,
                &board,
                status,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.creating = false;
                match result {
                    Ok(id) => {
                        this.inputs
                            .new_card
                            .update(cx, |input, cx| input.set_text(String::new(), cx));
                        let board = (this.data.as_ref())
                            .map(|d| d.board.board_id.clone())
                            .unwrap_or_default();
                        let card = Card::made(provider, id, board, made_title, made_status);
                        this.made.push((card, std::time::Instant::now()));
                        this.keep_made();
                        this.reload(true, cx);
                    }
                    Err(error) => this.toast(format!("The card was not made. {error}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Takes card `id` off the board at once and deletes it in the
    /// tracker; a refusal puts it back with a note.
    pub(super) fn delete_card(&mut self, id: &str, cx: &mut Context<Self>) {
        self.made.retain(|(card, _)| card.id != id);
        let Some(data) = self.data.as_mut() else {
            return;
        };
        let Some(moved) = model::take_card(&mut data.board, id) else {
            return;
        };
        let (board, item) = (moved.card.board_id.clone(), id.to_owned());
        if self.selected.as_deref() == Some(id) {
            self.selected = None;
        }
        self.write(
            "Deleting the card",
            Undo::Move(moved),
            move |client, _| client.delete_item(&board, &item),
            cx,
        );
    }

    /// Puts the cards made here that the tracker does not list yet at the
    /// top of their lanes; forgets them once listed, or after two minutes.
    fn keep_made(&mut self) {
        const KEEP: Duration = Duration::from_secs(120);
        let Some(data) = self.data.as_mut() else {
            return;
        };
        let board = &mut data.board;
        self.made.retain(|(card, at)| {
            at.elapsed() < KEEP && board.cards().all(|listed| listed.id != card.id)
        });
        for (card, _) in &self.made {
            let label = card.status.as_ref().map(|s| s.label.as_str());
            let lane = (board.lanes.iter_mut())
                .position(|l| l.label.as_deref() == label)
                .or_else(|| board.lanes.iter().position(|l| l.label.is_none()));
            if let Some(lane) = lane {
                board.lanes[lane].cards.insert(0, card.clone());
            }
        }
    }

    pub(super) fn undo(&mut self, undo: Undo) {
        let Some(data) = self.data.as_mut() else {
            return;
        };
        let board = &mut data.board;
        match undo {
            Undo::Move(moved) => model::revert(board, moved),
            Undo::Card(card) => model::replace_card(board, card),
            Undo::ToBacklog(moved) => {
                if let Some(backlog) = self.backlog.as_mut() {
                    backlog.retain(|c| c.id != moved.card.id);
                }
                model::revert(board, moved);
            }
            Undo::FromBacklog { card, index } => {
                model::take_card(board, &card.id);
                let backlog = self.backlog.get_or_insert_with(Vec::new);
                backlog.insert(index.min(backlog.len()), card);
            }
        }
    }

    /// The cards each lane shows after the filters, by lane.
    pub(super) fn visible_columns(&self) -> Vec<Vec<String>> {
        let Some(data) = self.data.as_ref() else {
            return Vec::new();
        };
        self.shown_lanes()
            .into_iter()
            .map(|ix| {
                let lane = &data.board.lanes[ix];
                if self.collapsed.contains(lane.title()) {
                    return Vec::new();
                }
                lane.cards
                    .iter()
                    .filter(|c| self.keeps(c))
                    .map(|c| c.id.clone())
                    .collect()
            })
            .collect()
    }

    fn step(&mut self, step: model::Step, cx: &mut Context<Self>) {
        let columns = self.visible_columns();
        if let Some(id) = model::step(&columns, self.selected.as_deref(), step) {
            self.selected = Some(id);
            cx.notify();
        }
    }

    /// Escape: closes the open menu, else leaves the search (clearing it),
    /// else closes the drawer, else drops the selection.
    fn on_clear(&mut self, _: &Clear, window: &mut Window, cx: &mut Context<Self>) {
        // A card being added first: its field goes away.
        if self.adding.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
            return;
        }
        let searching = self.inputs.search.focus_handle(cx).is_focused(window);
        // The drawer's own menu, or what it edits in place, first.
        if let Some(detail) = self.detail.as_ref()
            && detail.view.update(cx, |view, cx| {
                view.dismiss_menu(cx) || view.stop_editing(cx)
            })
        {
            cx.notify();
            return;
        }
        if self.menu.take().is_none() {
            if searching {
                self.inputs
                    .search
                    .update(cx, |input, cx| input.set_text(String::new(), cx));
                self.filters.query.clear();
                window.focus(&self.focus, cx);
            } else if self.detail.take().is_some() {
                window.focus(&self.focus, cx);
            } else {
                self.selected = None;
            }
        }
        cx.notify();
    }

    fn on_open(&mut self, _: &OpenCard, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selected.clone() {
            self.open_detail(id, window, cx);
        } else {
            cx.propagate();
        }
    }

    fn on_find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.inputs.search.focus_handle(cx), cx);
        cx.notify();
    }

    /// The rail beside the board in Sprint mode: the sprints, newest first.
    pub(crate) fn rail(&mut self, cx: &mut Context<Self>) -> AnyElement {
        header::rail(self, cx)
    }
}

impl gpui::Render for SprintBoardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !cx.has_active_drag() && self.drag.active() {
            // A drop outside every lane leaves the card where it was.
            self.drag = lanes::Drag::default();
        }
        if !cx.has_active_drag() && self.lane_drag.is_some() {
            self.lane_drag = None;
        }
        let root = div()
            .id("sprint-board")
            .debug_selector(|| "sprint-board".into())
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.reload(true, cx)))
            .on_action(cx.listener(Self::on_find))
            .on_action(cx.listener(Self::on_clear))
            .on_action(cx.listener(Self::on_open))
            .on_action(cx.listener(|this, _: &Left, _, cx| this.step(model::Step::Left, cx)))
            .on_action(cx.listener(|this, _: &Right, _, cx| this.step(model::Step::Right, cx)))
            .on_action(cx.listener(|this, _: &Up, _, cx| this.step(model::Step::Up, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.step(model::Step::Down, cx)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .text_color(content(0.92));
        let Some(body) = empty::state(self, cx) else {
            return root
                .child(header::header(self, cx))
                .children(header::view_tabs(self, cx))
                .child(header::toolbar(self, window, cx))
                .children(header::notices(self, cx))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .when(self.prefs.backlog, |d| d.child(backlog::panel(self, cx)))
                        .child(lanes::board(self, cx)),
                )
                .children(self.drawer(cx))
                .children(self.toast_view(cx))
                .children(menus::menu(self, cx));
        };
        root.child(body).children(menus::menu(self, cx))
    }
}

impl SprintBoardView {
    fn toast_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let toast = self.toast.as_ref()?;
        let card = div()
            .debug_selector(|| "sprint-toast".into())
            .max_w(px(520.))
            .px_4()
            .py(px(10.))
            .rounded(px(12.))
            .border_1()
            .border_color(content(0.1))
            .bg(floating_fill())
            .shadow(crate::popover::shadow())
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(12.))
            .child(icon("alert-circle", 14.).text_color(gpui::rgb(0xe2445c)))
            .child(div().flex_1().min_w_0().child(toast.text.clone()))
            .child(
                icon_button("sprint-toast-close", "Dismiss", "x").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.toast = None;
                        cx.notify();
                    },
                )),
            );
        let card = if cx.reduce_motion() {
            card.into_any_element()
        } else {
            card.with_animation(
                ("sprint-toast", toast.id),
                Animation::new(Duration::from_millis(180)),
                |el, t| el.opacity(t).mb(px(8. * (1. - t))),
            )
            .into_any_element()
        };
        Some(
            div()
                .absolute()
                .bottom(px(18.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(card)
                .into_any_element(),
        )
    }
}

// ---------------------------------------------------------------------------
// Fetching.

/// What a fetch asks for.
struct Request {
    dir: PathBuf,
    project: Option<PathBuf>,
    picked: Option<PickedBoard>,
    focus: Option<PickedBoard>,
    sprint: Option<String>,
    refresh: bool,
    /// Ask the tracker; otherwise the cache alone.
    live: bool,
    backlog: bool,
    /// List the account's boards when nothing is bound (the board's
    /// picker; the My sprint panel does without).
    boards: bool,
    today: NaiveDate,
}

/// What a fetch brought back.
struct Loaded {
    provider: Provider,
    binding: Option<TrackerBinding>,
    bound: bool,
    /// Whether a token is saved (live fetches only).
    connected: Option<bool>,
    /// `None` without a binding.
    view: Option<Result<Option<SprintView>, TrackerError>>,
    schema: Option<BoardSchema>,
    views: Option<Views>,
    backlog: Option<Result<Vec<Card>, String>>,
    /// The boards to pick from, without a binding.
    boards: Option<Result<Vec<Container>, String>>,
    account: Option<Account>,
    links: CardLinks,
}

/// The tracker a board comes from when no project binding says which: the
/// board picker's and a note's boards (monday.com, the only one so far).
pub(crate) const FALLBACK_PROVIDER: Provider = Provider::Monday;

/// The tracker a kanban task's `source.provider` id names.
pub(crate) fn provider_named(id: &str) -> Option<Provider> {
    Provider::ALL.into_iter().find(|p| p.id() == id)
}

/// The icon of `provider`'s brand.
pub(crate) fn provider_icon(provider: Provider) -> &'static str {
    match provider {
        Provider::Monday => "inbox-monday",
        Provider::Linear => "inbox-linear",
        Provider::GitHub => "inbox-github",
        Provider::Jira => "inbox-jira",
    }
}

/// Button labels that name the tracker (tooltips take static text).
pub(crate) struct ProviderLabels {
    pub refresh: &'static str,
    pub open_board: &'static str,
    pub open_card: &'static str,
}

pub(crate) fn provider_labels(provider: Provider) -> ProviderLabels {
    match provider {
        Provider::Monday => ProviderLabels {
            refresh: "Refresh from monday.com (⌘R)",
            open_board: "Open the board in monday.com",
            open_card: "Open in monday.com",
        },
        Provider::Linear => ProviderLabels {
            refresh: "Refresh from Linear (⌘R)",
            open_board: "Open the team in Linear",
            open_card: "Open in Linear",
        },
        Provider::GitHub => ProviderLabels {
            refresh: "Refresh from GitHub (⌘R)",
            open_board: "Open the project on GitHub",
            open_card: "Open on GitHub",
        },
        Provider::Jira => ProviderLabels {
            refresh: "Refresh from Jira (⌘R)",
            open_board: "Open the board in Jira",
            open_card: "Open in Jira",
        },
    }
}

/// The cards of the sprint `project` works from (its open sprint, or the
/// whole board), for `@` mentions; `None` when the project binds no tracker
/// board or it could not be read. Fresh cache answers without a request.
pub(crate) fn mention_cards(
    data_dir: &std::path::Path,
    project: &std::path::Path,
) -> Option<(Provider, Vec<Card>)> {
    let (_, config) = writeback::find_config(project)?;
    let (provider, binding) = config.into_binding()?;
    if binding.board.is_empty() {
        return None;
    }
    let client = live_client(provider, Some(project)).unwrap_or_else(|_| cached_client(provider));
    let cache = Cache::new(data_dir, provider);
    let view = sprint::load(client.as_ref(), &cache, &binding, None, false, today()).ok()??;
    Some((provider, view.board.cards().cloned().collect()))
}

/// A client that never goes online: every read falls back to the cache.
pub(super) fn cached_client(provider: Provider) -> Box<dyn SprintTracker> {
    integrations::offline(provider)
}

/// A client with the saved token; for GitHub, `project`'s GitHub account.
/// Tests never reach the credential store or the network.
pub(crate) fn live_client(
    provider: Provider,
    project: Option<&std::path::Path>,
) -> Result<Box<dyn SprintTracker>, TrackerError> {
    #[cfg(test)]
    {
        let _ = (provider, project);
        Err(TrackerError::NotConnected)
    }
    #[cfg(not(test))]
    {
        integrations::connect_sprints_in(provider, project)
    }
}

pub(super) fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

/// The board shown instead (a monday note's), else the project's binding,
/// else one for the board picked for it. The project's binding stays when
/// it works from the focused board. Answers the board's tracker, the
/// binding and whether it is the project's.
fn binding_for(
    project: Option<&PathBuf>,
    picked: Option<PickedBoard>,
    focus: Option<PickedBoard>,
) -> (Provider, Option<TrackerBinding>, bool) {
    let bound = project
        .and_then(|p| writeback::find_config(p))
        .and_then(|(_, config)| config.into_binding())
        .filter(|(_, b)| !b.board.is_empty());
    if let Some(focus) = focus {
        if let Some((provider, bound)) = bound.filter(|(_, b)| b.works_from(&focus.id)) {
            return (provider, Some(bound), true);
        }
        let binding = TrackerBinding {
            board: focus.id,
            board_name: focus.name,
            ..Default::default()
        };
        return (FALLBACK_PROVIDER, Some(binding), false);
    }
    if let Some((provider, bound)) = bound {
        return (provider, Some(bound), true);
    }
    let picked = picked.map(|p| TrackerBinding {
        board: p.id,
        board_name: p.name,
        ..Default::default()
    });
    (FALLBACK_PROVIDER, picked, false)
}

fn fetch(request: Request) -> Loaded {
    let (provider, binding, bound) =
        binding_for(request.project.as_ref(), request.picked, request.focus);
    let cache = Cache::new(&request.dir, provider);
    let links = CardLinks::load(&request.dir);
    let mut account = cache.account();
    let (client, connected) = if request.live {
        match live_client(provider, request.project.as_deref()) {
            Ok(client) => (client, Some(true)),
            Err(_) => (cached_client(provider), Some(false)),
        }
    } else {
        (cached_client(provider), None)
    };
    let client = client.as_ref();
    if connected == Some(true)
        && account.is_none()
        && let Ok(me) = client.me()
    {
        let _ = cache.save_account(&me);
        account = Some(me);
    }
    let mut loaded = Loaded {
        provider,
        binding: binding.clone(),
        bound,
        connected,
        view: None,
        schema: None,
        views: None,
        backlog: None,
        boards: None,
        account,
        links,
    };
    let Some(binding) = binding else {
        if request.boards {
            loaded.boards = Some(
                sprint::board_list(client, &cache, request.refresh && request.live)
                    .map_err(|e| e.to_string()),
            );
        }
        return loaded;
    };
    let view = sprint::load(
        client,
        &cache,
        &binding,
        request.sprint.as_deref(),
        request.refresh,
        request.today,
    );
    if let Ok(Some(view)) = &view {
        if let Some(snapshot) = cache.board(&view.board.board_id) {
            let me = loaded.account.as_ref().map(|a| a.id.as_str());
            loaded.views = Some(Views::of(&snapshot, me));
            loaded.schema = Some(snapshot.schema);
        }
        if request.backlog {
            loaded.backlog = Some(backlog_cards(
                client,
                &cache,
                &binding,
                view,
                request.refresh,
            ));
        }
    }
    loaded.view = Some(view);
    loaded
}

/// The backlog's items as cards, or why there are none.
fn backlog_cards(
    client: &dyn SprintTracker,
    cache: &Cache,
    binding: &TrackerBinding,
    view: &SprintView,
    refresh: bool,
) -> Result<Vec<Card>, String> {
    let snapshot = sprint::backlog(client, cache, &view.source, refresh)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "This sprint source has no backlog board yet.".to_owned())?;
    let roles = binding.roles_for(&snapshot.schema);
    let done = binding.label_for(StatusKey::Done);
    Ok(snapshot
        .items
        .iter()
        .map(|item| Card::from_item(item, &snapshot.schema, &roles, done))
        .filter(|card| !card.done)
        .collect())
}

/// A small caption over a value, as in the drawer and the summary strip.
pub(super) fn caption(text: impl Into<gpui::SharedString>) -> gpui::Div {
    div()
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(content(0.45))
        .child(text.into())
}
